/** GTD operations, independent of MCP and of how Everdo is driven. */

import { Database, SQLiteError } from 'bun:sqlite';

import { type Fields, type ImportDocument, importItem, newId } from './changes.ts';
import type { EverdoDatabase, Item, Row, Tag } from './database.ts';
import { toEpoch } from './dates.ts';
import { EverdoError } from './errors.ts';
import { log } from './log.ts';
import {
  CLEAR_COLUMNS,
  ENERGY_CODES,
  type ItemFields,
  type ItemUpdate,
  LIST_CODES,
  type ListQuery,
  type NewItem,
  nameOf,
  TYPE_CODES,
} from './model.ts';
import { TagResolver } from './tags.ts';

export interface JsonImporter {
  /**
   * Imports the document returned by `build`, calling it as late as possible.
   * `confirm` resolves once Everdo has stored the document, or rejects.
   */
  run(build: () => ImportDocument, confirm: () => Promise<void>): Promise<void>;
}

export interface Inbox {
  /** Creates an inbox item and returns its id. */
  add(title: string, note: string | null, focused: boolean): Promise<string>;
}

export interface Dependencies {
  database: EverdoDatabase;
  importer: JsonImporter;
  inbox: Inbox;
  lockPath: string;
  /** Unix time in whole seconds. */
  clock?: () => number;
  confirmTimeoutMs?: number;
}

type Changes = Map<string, Fields>;

const PARENT_TYPE: Record<string, string> = { a: 'p', n: 'l' };
const POLL_MS = 100;

export class EverdoService {
  readonly #database: EverdoDatabase;

  readonly #importer: JsonImporter;

  readonly #inbox: Inbox;

  readonly #lockPath: string;

  readonly #clock: () => number;

  readonly #confirmTimeoutMs: number;

  constructor({ database, importer, inbox, lockPath, clock, confirmTimeoutMs }: Dependencies) {
    this.#database = database;
    this.#importer = importer;
    this.#inbox = inbox;
    this.#lockPath = lockPath;
    this.#clock = clock ?? (() => Math.floor(Date.now() / 1000));
    this.#confirmTimeoutMs = confirmTimeoutMs ?? 15_000;
  }

  listItems(query: ListQuery) {
    return this.#database.listItems(query);
  }

  get(id: string): Item {
    return this.#database.get(this.#database.resolveId(id));
  }

  tags(): Tag[] {
    return this.#database.tags();
  }

  secondsSinceLastSync(): number | null {
    const last = this.#database.lastSync();
    return last === null ? null : Math.max(0, this.#clock() - last);
  }

  async capture(title: string, note: string | null, focused: boolean): Promise<Item> {
    return this.#database.get(await this.#inbox.add(title, note, focused));
  }

  async create(items: NewItem[], createMissingTags: boolean): Promise<Item[]> {
    const tags = new TagResolver(this.#database.tags(), createMissingTags);
    const now = this.#clock();
    const newRows = new Map<string, Row>();
    const changes: Changes = new Map();
    items.forEach((item, index) => {
      const id = newId();
      const type = TYPE_CODES[item.type];
      newRows.set(id, {
        id,
        title: item.title,
        type,
        list: type === 'a' ? 'i' : 'a',
        // Everdo orders siblings by creation time, in whole seconds.
        created_on: now - (items.length - 1 - index),
        is_focused: 0,
        num_parallel_actions: type === 'p' ? 1 : null,
        tags: [],
      });
      changes.set(id, { title: item.title, ...this.#fieldChanges(item, tags) });
    });
    return this.#write(changes, newRows, tags);
  }

  async update(updates: ItemUpdate[], createMissingTags: boolean): Promise<Item[]> {
    const tags = new TagResolver(this.#database.tags(), createMissingTags);
    const changes: Changes = new Map();
    updates.forEach((update) => {
      const fields: Fields = {
        ...Object.fromEntries(
          update.clear.map((name) => [CLEAR_COLUMNS[name], name === 'tags' ? [] : null]),
        ),
        ...(update.title != null && { title: update.title }),
        ...this.#fieldChanges(update, tags),
      };
      if (!Object.keys(fields).length) {
        throw new EverdoError(`Update for '${update.id}' has nothing to change`);
      }
      const id = this.#database.resolveId(update.id);
      changes.set(id, { ...changes.get(id), ...fields });
    });
    return this.#write(changes, new Map(), tags);
  }

  async setCompleted(ids: string[], completed: boolean): Promise<Item[]> {
    const changes: Changes = new Map();
    this.#database.rows(ids.map((id) => this.#database.resolveId(id))).forEach((row, id) => {
      if (completed && row.schedule) {
        throw new EverdoError(
          `'${row.title}' is a repeating template; complete one of the actions it creates, ` +
            'or trash the template to stop repeating',
        );
      }
      changes.set(id, {
        completed_on: completed ? this.#clock() : null,
        ...(!completed && row.list === 'r' && { list: 'a' }),
      });
    });
    return this.#write(changes);
  }

  async trash(ids: string[]): Promise<Item[]> {
    return this.#write(new Map(ids.map((id) => [this.#database.resolveId(id), { list: 'd' }])));
  }

  #fieldChanges(item: ItemFields, tags: TagResolver): Fields {
    const changes: Fields = {};
    if (item.waiting_for != null) {
      changes.contact_id = tags.resolve(item.waiting_for, 'contact');
      changes.list = 'w';
    }
    if (item.start_date != null) {
      changes.start_date = toEpoch(item.start_date);
      changes.list = 's';
    }
    if (item.list != null) changes.list = LIST_CODES[item.list];
    if (item.note != null) changes.note = item.note;
    if (item.parent_id != null) changes.parent_id = this.#database.resolveId(item.parent_id);
    if (item.tags != null) {
      changes.tags = [...new Set(item.tags.map((title) => tags.resolve(title, 'label')))];
    }
    if (item.due_date != null) changes.due_date = toEpoch(item.due_date);
    if (item.time_minutes != null) changes.time = item.time_minutes;
    if (item.energy != null) changes.energy = ENERGY_CODES[item.energy];
    if (item.focused != null) changes.is_focused = Number(item.focused);
    if (item.sequential != null) changes.num_parallel_actions = item.sequential ? 1 : null;
    return changes;
  }

  async #write(
    changes: Changes,
    newRows = new Map<string, Row>(),
    tags?: TagResolver,
  ): Promise<Item[]> {
    const ids = [...changes.keys()];
    const columns = this.#database.itemColumns();
    const currentRows = () => [...newRows, ...this.#database.rows(ids)];
    const build = () => {
      // Read again here: another computer's edit may have synced in while the import
      // dialog was opening, and a stale snapshot would silently revert it.
      const now = this.#clock();
      const rows = new Map(currentRows());
      return {
        items: ids.map((id) => importItem(rows.get(id) ?? {}, changes.get(id) ?? {}, columns, now)),
        tags: tags?.newTagDocuments(now) ?? [],
      };
    };

    this.#validate(currentRows().map(([id, row]) => ({ ...row, ...changes.get(id) })));
    await this.#exclusively(() => this.#importer.run(build, () => this.#confirm(changes, newRows)));
    log(`Wrote ${ids.length} item(s): ${ids.join(', ')}`);
    return ids.map((id) => this.#database.get(id));
  }

  /** The import accepts inconsistent data and corrupts lists later, so check first. */
  #validate(rows: Row[]): void {
    const parents = this.#database.rows(rows.flatMap((row) => row.parent_id ?? []));
    rows.forEach((row) => {
      const fail = (problem: string) => {
        throw new EverdoError(`'${row.title}': ${problem}`);
      };
      if (row.list === 'i' && row.type !== 'a') fail('only actions can be in the inbox');
      if (row.list === 's' && !row.start_date && !row.schedule) {
        fail('scheduled items need a start_date');
      }
      if (row.list === 'r' && !row.completed_on) fail('only completed items can be archived');
      if (row.num_parallel_actions && row.type !== 'p') fail('only a project can be sequential');
      if (row.parent_id) {
        const expected = PARENT_TYPE[row.type];
        if (!expected) fail(`a ${nameOf(TYPE_CODES, row.type)} cannot have a parent`);
        if (parents.get(row.parent_id)?.type !== expected) {
          fail(`parent_id must be a ${nameOf(TYPE_CODES, expected)}`);
        }
      }
    });
  }

  async #confirm(changes: Changes, newRows: Map<string, Row>): Promise<void> {
    const deadline = performance.now() + this.#confirmTimeoutMs;
    for (;;) {
      const rows = this.#database.rows(changes.keys());
      const missing = [...changes].filter(([id, fields]) => !matches(rows.get(id), fields));
      if (!missing.length) return;
      if (performance.now() >= deadline) {
        const ids = missing.map(([id]) => id).join(', ');
        const hint = [...newRows.values()].some((row) => row.type === 'p')
          ? " Everdo's free version silently rejects imports beyond 5 projects;" +
            ' complete or trash a project, or install a Pro key.'
          : '';
        throw new EverdoError(
          `Everdo ran the import but these items do not show the change: ${ids}.${hint}`,
        );
      }
      await Bun.sleep(POLL_MS);
    }
  }

  /**
   * Each MCP client starts its own process, and they all share a single Everdo window.
   * An SQLite transaction serves as the lock, because it also ends when its process dies.
   */
  async #exclusively(work: () => Promise<void>): Promise<void> {
    using lock = new Database(this.#lockPath);
    while (!tryLock(lock)) await Bun.sleep(POLL_MS);
    await work();
  }
}

function matches(row: Row | undefined, fields: Fields): boolean {
  return (
    row !== undefined &&
    Object.entries(fields).every(([key, value]) =>
      key === 'tags'
        ? Bun.deepEquals(row.tags.toSorted(), (value as string[]).toSorted())
        : row[key] === value,
    )
  );
}

function tryLock(lock: Database): boolean {
  try {
    lock.run('BEGIN EXCLUSIVE');
    return true;
  } catch (error) {
    if (error instanceof SQLiteError && error.code === 'SQLITE_BUSY') return false;
    throw error;
  }
}
