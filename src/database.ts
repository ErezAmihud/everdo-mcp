/**
 * Read-only access to Everdo's SQLite file.
 *
 * The developer endorses reading it while the app runs and warns against writing to it:
 * https://forum.everdo.net/t/read-only-api-features/2006
 */

import { Database, SQLiteError } from 'bun:sqlite';

import { toIsoDate, toIsoDateTime } from './dates.ts';
import { EverdoError } from './errors.ts';
import {
  ENERGY_CODES,
  type ListQuery,
  listName,
  nameOf,
  TAG_TYPE_CODES,
  TYPE_CODES,
  type View,
} from './model.ts';

/** An item's columns, with ids as upper-case hex. */
interface Columns {
  id: string;
  title: string;
  type: string;
  list: string;
  note?: string | null;
  parent_id?: string | null;
  contact_id?: string | null;
  schedule?: string | null;
  is_focused?: number;
  num_parallel_actions?: number | null;
  start_date?: number | null;
  due_date?: number | null;
  completed_on?: number | null;
  time?: number | null;
  energy?: number | null;
  [column: string]: unknown;
}

export interface Row extends Columns {
  tags: string[];
}

interface JoinedRow extends Columns {
  parent_title: string | null;
  contact_title: string | null;
}

export interface Tag {
  id: string;
  title: string;
  type: string;
}

export interface Item {
  id: string;
  title: string;
  children?: Item[];
  [field: string]: unknown;
}

const BUSY_TIMEOUT_MS = 5000;
const NOTE_PREVIEW_CHARS = 280;

const OPEN = "i.completed_on IS NULL AND i.list NOT IN ('d', 'r')";
// Everdo shows only the first N open actions of a project that has num_parallel_actions = N.
const AVAILABLE_IN_PROJECT = `(p.num_parallel_actions IS NULL OR p.num_parallel_actions > (
    SELECT count(*) FROM item s
    WHERE s.parent_id = i.parent_id AND s.id != i.id AND s.type = 'a' AND s.list = 'a'
      AND s.completed_on IS NULL
      AND (ifnull(s.position_child, 1e9), s.created_on, s.id)
        < (ifnull(i.position_child, 1e9), i.created_on, i.id)))`;
const FILTERS: Record<View, string> = {
  inbox: `${OPEN} AND i.list = 'i'`,
  next: `${OPEN} AND i.type = 'a' AND i.list = 'a'
    AND (p.id IS NULL OR (p.list = 'a' AND p.completed_on IS NULL))
    AND ${AVAILABLE_IN_PROJECT}`,
  waiting: `${OPEN} AND i.list = 'w'`,
  scheduled: `${OPEN} AND i.list = 's'`,
  someday: `${OPEN} AND i.list = 'm'`,
  focus: `${OPEN} AND i.is_focused = 1`,
  projects: `${OPEN} AND i.type = 'p' AND i.list = 'a'`,
  notebooks: `${OPEN} AND i.type = 'l'`,
  done: "i.completed_on IS NOT NULL AND i.list != 'd'",
  trash: "i.list = 'd'",
  all: OPEN,
};
const FROM_ITEMS = `FROM item i
  LEFT JOIN item p ON p.id = i.parent_id
  LEFT JOIN tag c ON c.id = i.contact_id`;
const DEFAULT_ORDER = 'ifnull(i.position_child, 1e9), ifnull(i.position_global, 1e9), i.created_on';
const ORDER: Partial<Record<View, string>> = {
  done: 'i.completed_on DESC',
  scheduled: 'i.start_date',
  focus: 'ifnull(i.position_focus, 1e9), i.created_on',
};

export class EverdoDatabase {
  readonly #path: string;

  constructor(path: string) {
    this.#path = path;
  }

  /** Every column of each item, plus `tags`: exactly what an import must send back. */
  rows(ids: Iterable<string>): Map<string, Row> {
    return this.#read((db) => {
      const found = [...ids].flatMap((id) => {
        const [row] = select<Columns>(db, 'SELECT * FROM item WHERE id = unhex(?)', id);
        const tags = 'SELECT tag_id AS id FROM tagitem WHERE item_id = unhex(?)';
        return row
          ? [[id, { ...row, tags: select<Tag>(db, tags, id).map((tag) => tag.id) }] as const]
          : [];
      });
      return new Map(found);
    });
  }

  itemColumns(): Set<string> {
    return this.#read(
      (db) =>
        new Set(select<{ name: string }>(db, 'PRAGMA table_info(item)').map(({ name }) => name)),
    );
  }

  resolveId(reference: string): string {
    const prefix = reference.replaceAll('-', '').trim();
    if (!/^[0-9a-f]{4,}$/i.test(prefix)) {
      throw new EverdoError(`Invalid item id '${reference}': expected at least 4 hex characters`);
    }
    const [match, ...others] = this.#read((db) =>
      select<{ id: string }>(db, "SELECT id FROM item WHERE hex(id) LIKE ? || '%' LIMIT 2", prefix),
    );
    if (!match) throw new EverdoError(`No item with id '${reference}'`);
    if (others.length) {
      throw new EverdoError(`Id '${reference}' is ambiguous; use more characters`);
    }
    return match.id;
  }

  tags(): Tag[] {
    return this.#read((db) =>
      select<Tag>(db, 'SELECT id, title, type FROM tag ORDER BY type, title').map((tag) => ({
        ...tag,
        type: nameOf(TAG_TYPE_CODES, tag.type) ?? tag.type,
      })),
    );
  }

  lastSync(): number | null {
    return this.#read(
      (db) => select<{ ts: number }>(db, 'SELECT max(ts) AS ts FROM sync_history')[0]?.ts ?? null,
    );
  }

  get(id: string): Item {
    return this.#read((db) => {
      const [row] = selectItems(db, 'i.id = unhex(?)', [id]);
      if (!row) throw new EverdoError(`No item with id '${id}'`);
      const children = selectItems(db, "i.parent_id = unhex(?) AND i.list != 'd'", [id]);
      return {
        ...describe(db, row),
        ...(children.length && { children: children.map((child) => preview(db, child)) }),
      };
    });
  }

  listItems({ view, project, tag, query, limit, offset }: ListQuery) {
    return this.#read((db) => {
      const where = [FILTERS[view]];
      const params: string[] = [];
      if (project != null) {
        where.push('i.parent_id = unhex(?)');
        params.push(findParent(db, project));
      }
      if (tag != null) {
        where.push(`unhex(?) IN (SELECT i.contact_id UNION ALL
          SELECT tag_id FROM tagitem WHERE item_id = i.id)`);
        params.push(findTag(db, tag));
      }
      if (query) {
        // Unlike LIKE, instr() has no wildcards to escape, but it is case-sensitive.
        where.push("instr(lower(i.title || char(10) || ifnull(i.note, '')), lower(?))");
        params.push(query);
      }
      const condition = where.join(' AND ');
      const count = `SELECT count(*) AS total ${FROM_ITEMS} WHERE ${condition}`;
      const total = select<{ total: number }>(db, count, ...params)[0]?.total ?? 0;
      const order = `${ORDER[view] ?? DEFAULT_ORDER}, i.id LIMIT ${limit} OFFSET ${offset}`;
      const page = selectItems(db, condition, params, order);
      return { total, items: page.map((row) => preview(db, row)) };
    });
  }

  #read<T>(query: (db: Database) => T): T {
    let db: Database | undefined;
    try {
      db = new Database(this.#path, { readonly: true });
      db.run(`PRAGMA busy_timeout = ${BUSY_TIMEOUT_MS}`);
      return query(db);
    } catch (error) {
      if (!(error instanceof SQLiteError)) throw error;
      throw new EverdoError(
        `Cannot read Everdo's database at ${this.#path}: ${error.message}. Is Everdo running?`,
        { cause: error },
      );
    } finally {
      db?.close();
    }
  }
}

function select<T extends object>(db: Database, sql: string, ...params: string[]): T[] {
  const rows = db.query<Record<string, unknown>, string[]>(sql).all(...params);
  // Everdo's only binary columns are ids.
  return rows.map(
    (row) =>
      Object.fromEntries(
        Object.entries(row).map(([column, value]) => [
          column,
          value instanceof Uint8Array ? value.toHex().toUpperCase() : value,
        ]),
      ) as T,
  );
}

function selectItems(db: Database, where: string, params: string[], order = DEFAULT_ORDER) {
  return select<JoinedRow>(
    db,
    `SELECT i.*, p.title AS parent_title, c.title AS contact_title
     ${FROM_ITEMS} WHERE ${where} ORDER BY ${order}`,
    ...params,
  );
}

function findParent(db: Database, reference: string): string {
  const [parent, ...others] = select<{ id: string }>(
    db,
    `SELECT id FROM item WHERE type IN ('p', 'l') AND list != 'd'
     AND (hex(id) = upper(?1) OR title = ?1 COLLATE NOCASE)`,
    reference,
  );
  if (!parent) throw new EverdoError(`No project or notebook with id or title '${reference}'`);
  if (others.length) {
    const ids = [parent, ...others].map(({ id }) => id).join(', ');
    throw new EverdoError(`Several projects are titled '${reference}'; use an id: ${ids}`);
  }
  return parent.id;
}

function findTag(db: Database, title: string): string {
  const [tag] = select<Tag>(db, 'SELECT id FROM tag WHERE title = ? COLLATE NOCASE', title);
  if (!tag) throw new EverdoError(`No tag titled '${title}'; use list_tags to see them`);
  return tag.id;
}

/** The model-facing shape. Empty fields are dropped to keep responses small. */
function describe(db: Database, row: JoinedRow): Item {
  const tags = select<{ title: string }>(
    db,
    `SELECT t.title FROM tagitem ti JOIN tag t ON t.id = ti.tag_id
     WHERE ti.item_id = unhex(?) ORDER BY t.title`,
    row.id,
  );
  const optional = {
    note: row.note,
    parent: row.parent_id && { id: row.parent_id, title: row.parent_title },
    tags: tags.length && tags.map((tag) => tag.title),
    waiting_for: row.contact_title,
    focused: Boolean(row.is_focused),
    sequential: row.num_parallel_actions === 1,
    due_date: row.due_date != null && toIsoDate(row.due_date),
    start_date: row.start_date != null && toIsoDate(row.start_date),
    repeats: row.schedule && JSON.parse(row.schedule),
    time_minutes: row.time,
    energy: nameOf(ENERGY_CODES, row.energy),
    completed_on: row.completed_on && toIsoDateTime(row.completed_on),
  };
  return {
    id: row.id,
    title: row.title,
    type: nameOf(TYPE_CODES, row.type),
    list: listName(row.list, row.type),
    ...Object.fromEntries(Object.entries(optional).filter(([, value]) => value)),
  };
}

function preview(db: Database, row: JoinedRow): Item {
  if (!row.note || row.note.length <= NOTE_PREVIEW_CHARS) return describe(db, row);
  // Cutting an emoji in half would leave invalid text.
  const note = row.note.slice(0, NOTE_PREVIEW_CHARS).replace(/[\uD800-\uDBFF]$/, '');
  return { ...describe(db, { ...row, note }), note_truncated: true };
}
