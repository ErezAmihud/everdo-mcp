import { beforeEach, expect, test } from 'bun:test';

import { EverdoDatabase } from '../../src/database.ts';
import type { ListQuery } from '../../src/model.ts';
import type { EverdoService } from '../../src/service.ts';
import { FakeEverdo, NOW } from './fake-everdo.ts';

let everdo: FakeEverdo;
let service: EverdoService;

beforeEach(() => {
  everdo = new FakeEverdo();
  service = everdo.service();
});

const list = (view: ListQuery['view'], filters: Partial<ListQuery> = {}) =>
  service.listItems({ view, limit: 50, offset: 0, ...filters });
const titles = (...args: Parameters<typeof list>) => list(...args).items.map((item) => item.title);

test('next hides actions whose project is not active', () => {
  const active = everdo.addItem('F1', 'Active', { type: 'p' });
  const someday = everdo.addItem('F2', 'Later', { type: 'p', list: 'm' });
  const done = everdo.addItem('F3', 'Done', { type: 'p', completed_on: 5 });
  everdo.addItem('A1', 'do me', { parent_id: active });
  everdo.addItem('A2', 'later', { parent_id: someday });
  everdo.addItem('A3', 'finished', { parent_id: done });
  everdo.addItem('A4', 'standalone');
  everdo.addItem('A5', 'completed', { completed_on: 9 });
  expect(titles('next').sort()).toEqual(['do me', 'standalone']);
});

test('next honours sequential projects', () => {
  const project = everdo.addItem('F1', 'Seq', { type: 'p', num_parallel_actions: 1 });
  everdo.addItem('A1', 'second', { parent_id: project, position_child: 20 });
  everdo.addItem('A2', 'first', { parent_id: project, position_child: 10 });
  expect(titles('next')).toEqual(['first']);
  expect(titles('all', { project: 'Seq' })).toEqual(['first', 'second']);
});

test.each([
  ['inbox', 'i'],
  ['waiting', 'w'],
  ['someday', 'm'],
  ['scheduled', 's'],
  ['projects', 'p'],
  ['notebooks', 'l'],
  ['trash', 'd'],
  ['done', 'c'],
  ['focus', 'f'],
] as const)('view %s', (view, expected) => {
  [...'iwmsd'].forEach((code, n) => everdo.addItem(`A${n}`, code, { list: code }));
  everdo.addItem('B1', 'p', { type: 'p' });
  everdo.addItem('B2', 'l', { type: 'l' });
  everdo.addItem('B3', 'c', { completed_on: 5 });
  everdo.addItem('B4', 'f', { is_focused: 1 });
  expect(titles(view)).toEqual([expected]);
});

test('filters and paging', () => {
  const tag = everdo.addTag('BB', 'Work', 'a');
  for (let n = 0; n < 5; n += 1) {
    everdo.addItem(`A${n}`, `task ${n}`, { tags: n < 4 ? [tag] : [], note: '100% sure' });
  }
  const result = list('all', { tag: 'work', query: '100%', limit: 3 });
  expect([result.items.length, result.total]).toEqual([3, 4]);
});

test('query wildcards are literal', () => {
  everdo.addItem('A1', 'plain');
  expect(list('all', { query: '%' }).total).toBe(0);
});

test('unknown project and tag are errors', () => {
  expect(() => list('all', { project: 'nope' })).toThrow('project');
  expect(() => list('all', { tag: 'nope' })).toThrow('tag');
});

test('long notes are truncated in lists only, without splitting an emoji', () => {
  const note = `${'n'.repeat(279)}🎉${'n'.repeat(1000)}`;
  const id = everdo.addItem('A1', 'x', { note });
  expect(list('all').items[0]).toMatchObject({ note_truncated: true, note: 'n'.repeat(279) });
  expect(service.get(id).note).toBe(note);
});

test('a project includes its children', () => {
  const project = everdo.addItem('F1', 'P', { type: 'p' });
  everdo.addItem('A1', 'child', { parent_id: project });
  expect(service.get(project).children).toMatchObject([{ title: 'child' }]);
});

test('empty fields are left out', () => {
  const id = everdo.addItem('A1', 'x', { completed_on: NOW });
  expect(service.get(id)).toEqual({
    id,
    title: 'x',
    type: 'action',
    list: 'next',
    completed_on: '2026-12-31T12:00:00+02:00',
  });
});

test('a missing database is explained', () => {
  expect(() => new EverdoDatabase('/nonexistent/db').tags()).toThrow('Is Everdo running?');
});
