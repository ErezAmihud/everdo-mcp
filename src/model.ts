/**
 * Vocabulary shared by the tools, and its mapping to Everdo's documented JSON codes.
 *
 * Codes: https://everdo.net/docs/advanced/json
 */

import { z } from 'zod';

export const TYPE_CODES = { action: 'a', project: 'p', notebook: 'l', note: 'n' } as const;
export const LIST_CODES = {
  inbox: 'i',
  next: 'a',
  active: 'a',
  waiting: 'w',
  scheduled: 's',
  someday: 'm',
  trash: 'd',
  archive: 'r',
} as const;
export const ENERGY_CODES = { low: 1, medium: 2, high: 3 } as const;
export const TAG_TYPE_CODES = { area: 'a', contact: 'c', label: 'l' } as const;
/** Fields that `clear` accepts, and the import field behind each. */
export const CLEAR_COLUMNS = {
  note: 'note',
  due_date: 'due_date',
  start_date: 'start_date',
  time_minutes: 'time',
  energy: 'energy',
  parent_id: 'parent_id',
  tags: 'tags',
  waiting_for: 'contact_id',
} as const;

export const VIEWS = [
  'inbox',
  'next',
  'waiting',
  'scheduled',
  'someday',
  'focus',
  'projects',
  'notebooks',
  'done',
  'trash',
  'all',
] as const;

export function nameOf(codes: Record<string, string | number>, code: unknown): string | undefined {
  return Object.keys(codes).find((name) => codes[name] === code);
}

export function listName(list: string, type: string): string | undefined {
  return list === 'a' && type !== 'a' ? 'active' : nameOf(LIST_CODES, list);
}

const namesIn = <T extends object>(codes: T) => z.enum(Object.keys(codes) as (keyof T & string)[]);
const text = (description: string) => z.string().nullish().describe(description);
const title = z.string().min(1).max(255);

// Models often send null for fields they mean to leave out, hence `nullish`.
const itemFields = z.strictObject({
  note: text('Markdown description'),
  list: namesIn(LIST_CODES)
    .nullish()
    .describe("'next' for actions; projects, notebooks and notes use 'active'"),
  parent_id: text('Project id (actions) or notebook id (notes)'),
  tags: z.array(z.string()).nullish().describe('Tag titles. Replaces the whole tag list'),
  waiting_for: text("Contact name; moves the item to 'waiting'"),
  due_date: text('YYYY-MM-DD'),
  start_date: text("YYYY-MM-DD; moves the item to 'scheduled'"),
  time_minutes: z.int().min(1).nullish().describe('Time estimate'),
  energy: namesIn(ENERGY_CODES).nullish(),
  focused: z.boolean().nullish(),
  sequential: z
    .boolean()
    .nullish()
    .describe('Projects only: show one action at a time in Next. Default for new projects'),
});

export const newItem = itemFields.extend({ title, type: namesIn(TYPE_CODES).default('action') });

export const itemUpdate = itemFields
  .extend({
    id: z.string().describe('Item id, or an unambiguous prefix of one'),
    title: title.nullish(),
    clear: z.array(namesIn(CLEAR_COLUMNS)).default([]),
  })
  .describe('Fields left out stay unchanged. Use `clear` to empty a field.');

export const listQuery = z.strictObject({
  view: z.enum(VIEWS).default('next'),
  project: text('Project/notebook id or title'),
  tag: text('Tag or contact title'),
  query: text('Text in the title or note'),
  limit: z.int().min(1).max(500).default(50),
  offset: z.int().min(0).default(0),
});

export type ItemFields = z.infer<typeof itemFields>;
export type NewItem = z.infer<typeof newItem>;
export type ItemUpdate = z.infer<typeof itemUpdate>;
export type ListQuery = z.infer<typeof listQuery>;
export type View = ListQuery['view'];
