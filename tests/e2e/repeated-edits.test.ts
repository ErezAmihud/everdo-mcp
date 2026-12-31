/** No edit gets lost, however it lines up with the sync ticks. */

import { expect, test } from 'bun:test';

import { eventually, useComputers } from './harness.ts';

const { companion, desktop } = useComputers();

test('repeated edits are never lost', async () => {
  // Guards the changed_ts margin: without it, some imports missed a client's sync tick.
  const { id } = await companion.mcp<{ id: string }>('capture', { title: 'edit 0' });
  for (let n = 1; n <= 8; n += 1) {
    const title = `edit ${n}`;
    await companion.mcp('update_items', { updates: [{ id, title }] });
    await eventually(() => desktop.item(title), title);
  }
});

test('an edit leaves all other columns alone', async () => {
  // One of the examples that a new Everdo database starts with.
  const title = 'This is a repeating action';
  const readItem = async () => {
    const { schedule, ...columns } = (await companion.item(title)) ?? {};
    return { ...columns, schedule: JSON.parse(String(schedule)) } as Record<string, unknown>;
  };
  const before = await readItem();
  await companion.mcp('update_items', { updates: [{ id: before.id, energy: 'high' }] });
  const after = await readItem();
  const allowed = new Set(['energy', 'energy_ts', 'changed_ts', 'sync_id']);
  const changed = Object.keys(after).filter((key) => !Bun.deepEquals(after[key], before[key]));
  expect(changed.filter((key) => !allowed.has(key))).toEqual([]);
  expect(after.energy).toBe(3);
});
