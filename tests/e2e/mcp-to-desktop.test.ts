/** MCP writes arrive on another computer, and the two agree on the result. */

import { expect, test } from 'bun:test';

import { eventually, useComputers } from './harness.ts';

const { companion, desktop } = useComputers();

test('MCP changes reach the other computer', async () => {
  await companion.mcp('capture', { title: 'captured', note: 'n' });
  await eventually(() => desktop.item('captured'), 'capture');

  const trip = { title: 'Trip', type: 'project' };
  const [project] = await companion.mcp('create_items', { items: [trip] });
  const pack = {
    title: 'Pack bags',
    list: 'next',
    parent_id: project?.id,
    tags: ['travel'],
    due_date: '2027-01-05',
  };
  const [action] = await companion.mcp('create_items', {
    items: [pack],
    create_missing_tags: true,
  });
  const id = action?.id ?? '';
  const synced = await eventually(() => desktop.item('Pack bags'), 'create');
  expect(synced).toMatchObject({ parent_id: project?.id, due_date: 1_799_100_000 });
  const tags = await desktop.sql(
    'SELECT t.title FROM tagitem ti JOIN tag t ON t.id = ti.tag_id WHERE hex(item_id) = ?',
    id,
  );
  expect(tags).toEqual([{ title: 'travel' }]);

  await companion.mcp('update_items', { updates: [{ id, title: 'Pack light' }] });
  await eventually(() => desktop.item('Pack light'), 'update');
  await companion.mcp('complete_items', { ids: [id] });
  await eventually(async () => (await desktop.item('Pack light'))?.completed_on, 'complete');
  await companion.mcp('trash_items', { ids: [id] });
  await eventually(async () => (await desktop.item('Pack light'))?.list === 'd', 'trash');
});

test('the next view matches the UI', async () => {
  const [sequential, someday] = await companion.mcp('create_items', {
    items: ['Sequential', 'Someday'].map((title) => ({ title, type: 'project' })),
  });
  const steps = [
    { title: 'Sequential step 1', parent_id: sequential?.id },
    { title: 'Sequential step 2', parent_id: sequential?.id },
    { title: 'Someday step', parent_id: someday?.id },
  ];
  await companion.mcp('create_items', { items: steps.map((step) => ({ ...step, list: 'next' })) });
  await companion.mcp('update_items', { updates: [{ id: someday?.id, list: 'someday' }] });
  await eventually(async () => (await desktop.item('Someday'))?.list === 'm', 'someday project');

  const listed = await companion.mcp<{ items: { title: string }[] }>('list_items', {
    view: 'next',
    limit: 500,
  });
  await desktop.keys('Escape', '2');
  const text = await desktop.run('text');
  const lines = new Set(text.split('\n').map((line) => line.trim().replace(/\s+/g, ' ')));
  const actions = await desktop.sql(
    `SELECT i.title, trim(i.title || ' ' || ifnull(p.title, '')) AS line
     FROM item i LEFT JOIN item p ON p.id = i.parent_id WHERE i.type = 'a'`,
  );
  // A row reads "title project" for actions that belong to a project.
  const shown = actions.filter(({ line }) => lines.has(String(line))).map(({ title }) => title);
  const titles = listed.items.map(({ title }) => title);
  expect(new Set<unknown>(titles)).toEqual(new Set(shown));
  expect(titles).toContain('Sequential step 1');
  expect(titles).not.toContain('Sequential step 2');
});
