/** Changes that start elsewhere: the UI, a sync client, parallel sessions, a late computer. */

import { expect, test } from 'bun:test';

import { docker, eventually, useComputers } from './harness.ts';

const { companion, desktop } = useComputers();

test('UI changes reach the MCP', async () => {
  const title = 'typed on desktop';
  await desktop.typeInboxItem(title);
  await eventually(() => companion.item(title), 'UI create');
  const listed = await companion.mcp('list_items', { view: 'inbox', query: title });
  expect(listed).toMatchObject({ total: 1 });
});

test('the MCP also works on a sync client', async () => {
  const { id } = await desktop.mcp<{ id: string }>('capture', { title: 'from client' });
  await eventually(() => companion.item('from client'), 'client capture');
  await desktop.mcp('update_items', { updates: [{ id, title: 'client edit' }] });
  await eventually(() => companion.item('client edit'), 'client update');
});

test('parallel MCP clients do not collide', async () => {
  const titles = [0, 1, 2].map((n) => `parallel ${n}`);
  await Promise.all(titles.map((title) => companion.mcp('create_items', { items: [{ title }] })));
  const items = await Promise.all(titles.map((title) => companion.item(title)));
  expect(items.map((item) => item?.title)).toEqual(titles);
});

test('a computer that was off catches up', async () => {
  const { id } = await companion.mcp<{ id: string }>('capture', { title: 'before shutdown' });
  await eventually(() => desktop.item('before shutdown'), 'before shutdown');
  await docker('stop', desktop.name);
  await companion.mcp('update_items', { updates: [{ id, title: 'while off' }] });
  // Outlive the changed_ts margin, so catching up cannot depend on it.
  await Bun.sleep(20_000);
  await docker('start', desktop.name);
  await desktop.waitHealthy();
  await eventually(() => desktop.item('while off'), 'catch up after restart');
});
