import { beforeEach, expect, test } from 'bun:test';

import { itemUpdate, newItem } from '../../src/model.ts';
import type { EverdoService } from '../../src/service.ts';
import { FakeEverdo, NOW } from './fake-everdo.ts';

let everdo: FakeEverdo;
let service: EverdoService;

beforeEach(() => {
  everdo = new FakeEverdo();
  service = everdo.service();
});

type Input = Record<string, unknown>;
const create = (items: Input[], createMissingTags = false) =>
  service.create(
    items.map((item) => newItem.parse(item)),
    createMissingTags,
  );
const update = (...updates: Input[]) =>
  service.update(
    updates.map((item) => itemUpdate.parse(item)),
    false,
  );
const changedColumns = (before: Input, after: Input) =>
  Object.keys(after).filter((column) => !Bun.deepEquals(after[column], before[column]));

test('an update changes only the requested field', async () => {
  const fields = { note: 'keep', time: 30, notification_time: 123, hide_note: 1, energy: 2 };
  const id = everdo.addItem('A1', 'Old', fields);
  const before = everdo.row(id);
  await update({ id, title: 'New' });
  const after = everdo.row(id);
  expect(after.title).toBe('New');
  expect(changedColumns(before, after).sort()).toEqual([
    'changed_ts',
    'sync_id',
    'title',
    'title_ts',
  ]);
});

test('an update is visible to incremental sync', async () => {
  // Sync skips items whose changed_ts is older than a peer's last sync tick.
  const id = everdo.addItem('A1', 'Old', { sync_id: null });
  await update({ id, title: 'New' });
  const row = everdo.row(id);
  expect(row).toMatchObject({ sync_id: id, title_ts: NOW });
  expect(row.changed_ts).toBeGreaterThan(NOW);
  expect(row.changed_ts).toBeLessThanOrEqual(NOW + 30);
});

test('an edit that synced in just before the import is kept', async () => {
  const id = everdo.addItem('A1', 'Title', { note: 'old note' });
  everdo.beforeBuild = () => everdo.addItem('A1', 'Title', { note: 'from other computer' });
  await update({ id, time_minutes: 5 });
  expect(everdo.row(id)).toMatchObject({ note: 'from other computer', time: 5 });
});

test('dates are local midnight', async () => {
  const id = everdo.addItem('A1', 'Pay');
  const [result] = await update({ id, due_date: '2027-01-05' });
  // Measured from the UI in Asia/Jerusalem.
  expect(everdo.row(id).due_date).toBe(1_799_100_000);
  expect(result?.due_date).toBe('2027-01-05');
});

test.each(['2027-02-30', '05/01/2027', 'tomorrow'])('date %s is rejected', async (date) => {
  const id = everdo.addItem('A1', 'x');
  await expect(update({ id, due_date: date })).rejects.toThrow('YYYY-MM-DD');
});

test('clear removes values', async () => {
  const id = everdo.addItem('A1', 'x', { due_date: 1_799_100_000, note: 'n' });
  await update({ id, clear: ['due_date', 'note'] });
  expect(everdo.row(id)).toMatchObject({ due_date: null, note: null });
});

test('null means unchanged', async () => {
  const id = everdo.addItem('A1', 'x', { note: 'n' });
  await update({ id, title: 'y', note: null });
  expect(everdo.row(id)).toMatchObject({ title: 'y', note: 'n' });
});

test('setting a start date schedules the item', async () => {
  const id = everdo.addItem('A1', 'x');
  await update({ id, start_date: '2027-01-05' });
  expect(everdo.row(id).list).toBe('s');
});

test('scheduled without a date is rejected', async () => {
  const id = everdo.addItem('A1', 'x');
  await expect(update({ id, list: 'scheduled' })).rejects.toThrow('start_date');
  expect(everdo.imports).toEqual([]);
});

test('create a project with children and a new tag', async () => {
  everdo.addTag('BB', 'Work', 'a');
  const [project] = await create([{ title: 'Trip', type: 'project' }]);
  const [child] = await create(
    [{ title: 'Pack', list: 'next', parent_id: project?.id, tags: ['work', 'travel'] }],
    true,
  );
  expect(project?.list).toBe('active');
  expect(child).toMatchObject({
    parent: { id: project?.id, title: 'Trip' },
    tags: ['Work', 'travel'],
  });
});

test('new projects are sequential like in the UI', async () => {
  const created = await create([
    { title: 'A', type: 'project' },
    { title: 'B', type: 'project', sequential: false },
  ]);
  const parallel = () => created.map(({ id }) => everdo.row(id).num_parallel_actions);
  expect(parallel()).toEqual([1, null]);
  await update({ id: created[0]?.id, sequential: false });
  expect(parallel()).toEqual([null, null]);
});

test('batch order is kept in sequential projects', async () => {
  // Everdo orders siblings by creation time, so a batch must not share one timestamp.
  const project = everdo.addItem('F1', 'P', { type: 'p', num_parallel_actions: 1 });
  const steps = [0, 1, 2].map((n) => ({ title: `step ${n}`, list: 'next', parent_id: project }));
  const created = await create(steps);
  expect(created.map(({ id }) => everdo.row(id).created_on)).toEqual([NOW - 2, NOW - 1, NOW]);
  const next = service.listItems({ view: 'next', limit: 50, offset: 0 });
  expect(next.items.map((item) => item.title)).toEqual(['step 0']);
});

test('a dropped project mentions the free version limit', async () => {
  everdo.ignoreImports = true;
  await expect(create([{ title: 'P', type: 'project' }])).rejects.toThrow('5 projects');
});

test('a silent import failure is reported', async () => {
  const id = everdo.addItem('A1', 'x');
  everdo.ignoreImports = true;
  await expect(update({ id, title: 'y' })).rejects.toThrow('do not show the change');
});

test('an unknown tag is an error by default', async () => {
  await expect(create([{ title: 'x', tags: ['travle'] }])).rejects.toThrow('travle');
  expect(everdo.imports).toEqual([]);
});

test('waiting_for creates a contact', async () => {
  const [item] = await create([{ title: 'Reply', waiting_for: 'Bob' }], true);
  expect(item).toMatchObject({ list: 'waiting', waiting_for: 'Bob' });
});

test('inconsistent items are rejected', async () => {
  const action = everdo.addItem('A1', 'just an action');
  await expect(create([{ title: 'x', sequential: true }])).rejects.toThrow('project');
  await expect(create([{ title: 'x', parent_id: action }])).rejects.toThrow('must be a project');
  await expect(create([{ title: 'x', type: 'project', list: 'inbox' }])).rejects.toThrow('inbox');
  await expect(create([{ title: 'x', list: 'archive' }])).rejects.toThrow('archived');
});

test('complete and reopen', async () => {
  const id = everdo.addItem('A1', 'x', { list: 'i' });
  await service.setCompleted([id], true);
  // The UI leaves the list alone too.
  expect(everdo.row(id)).toMatchObject({ completed_on: NOW, list: 'i' });
  await service.setCompleted([id], false);
  expect(everdo.row(id).completed_on).toBeNull();
});

test('reopening an archived item makes it active', async () => {
  const id = everdo.addItem('A1', 'x', { list: 'r', completed_on: 5 });
  await service.setCompleted([id], false);
  expect(everdo.row(id).list).toBe('a');
});

test('repeating templates cannot be completed, and keep their schedule', async () => {
  const id = everdo.addItem('A1', 'x', { list: 's', schedule: { type: 'Daily', period: 1 } });
  const { schedule } = everdo.row(id);
  await expect(service.setCompleted([id], true)).rejects.toThrow('repeating');
  await update({ id, title: 'y' });
  expect(everdo.row(id).schedule).toBe(schedule);
});

test('trash', async () => {
  const id = everdo.addItem('A1', 'x');
  expect(await service.trash([id])).toMatchObject([{ list: 'trash' }]);
});

test('a batch is a single import', async () => {
  const ids = [0, 1, 2].map((n) => everdo.addItem(`A${n}`, `${n}`));
  await service.setCompleted(ids, true);
  expect(everdo.imports).toHaveLength(1);
});

test('imports from parallel sessions take turns', async () => {
  let running = 0;
  everdo.beforeBuild = async () => {
    running += 1;
    expect(running).toBe(1);
    await Bun.sleep(20);
    running -= 1;
  };
  const ids = [0, 1, 2].map((n) => everdo.addItem(`A${n}`, `${n}`));
  await Promise.all(ids.map((id) => everdo.service().trash([id])));
  expect(everdo.imports).toHaveLength(3);
});

test('a unique id prefix is accepted and an ambiguous one is not', async () => {
  everdo.addItem('ABCD1111', 'one');
  everdo.addItem('ABCD1112', 'two');
  await update({ id: 'abcd1111', title: '1' });
  await expect(update({ id: 'ABCD111', title: 'x' })).rejects.toThrow('ambiguous');
  await expect(update({ id: 'FFFFFFFF', title: 'x' })).rejects.toThrow('No item');
});

test('an empty update is rejected', async () => {
  const id = everdo.addItem('A1', 'x');
  await expect(update({ id })).rejects.toThrow('nothing to change');
});

test('capture uses the official API', async () => {
  const item = await service.capture('Milk', null, true);
  expect(item).toMatchObject({ title: 'Milk', list: 'inbox', focused: true });
  expect(everdo.imports).toEqual([]);
});
