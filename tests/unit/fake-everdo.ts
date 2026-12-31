/** An in-process stand-in for Everdo that reproduces the import behaviour measured on 1.11.15. */

import { Database, type SQLQueryBindings } from 'bun:sqlite';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import type { ImportDocument } from '../../src/changes.ts';
import { EverdoDatabase } from '../../src/database.ts';
import { EverdoService } from '../../src/service.ts';
import schema from './everdo-schema.sql' with { type: 'text' };

process.env.TZ = 'Asia/Jerusalem';

export const NOW = Date.UTC(2026, 11, 31, 10) / 1000;
const ID_COLUMNS = new Set(['id', 'parent_id', 'contact_id', 'recurrent_task_id']);

type Values = Record<string, unknown>;

const padId = (id: string) => id.padEnd(32, '0').toUpperCase();

export class FakeEverdo {
  readonly directory = mkdtempSync(join(tmpdir(), 'everdo-mcp-test-'));

  readonly path = join(this.directory, 'db');

  readonly imports: ImportDocument[] = [];

  ignoreImports = false;

  beforeBuild?: () => unknown;

  readonly #db = new Database(this.path);

  constructor() {
    this.#db.run(schema);
  }

  service() {
    return new EverdoService({
      database: new EverdoDatabase(this.path),
      importer: this,
      inbox: {
        add: async (title, note, focused) =>
          this.addItem('CAFE', title, { note, is_focused: Number(focused), list: 'i' }),
      },
      lockPath: join(this.directory, 'lock'),
      clock: () => NOW,
      confirmTimeoutMs: 50,
    });
  }

  /** The service's `JsonImporter`. */
  async run(build: () => ImportDocument, confirm: () => Promise<void>) {
    await this.beforeBuild?.();
    const document = JSON.parse(JSON.stringify(build())) as ImportDocument;
    this.imports.push(document);
    if (!this.ignoreImports) this.#load(document);
    await confirm();
  }

  addItem(id: string, title: string, fields: Values = {}) {
    const item = { id: padId(id), title, type: 'a', list: 'a', created_on: 1000, ...fields };
    this.#load({ items: [item], tags: [] });
    return item.id;
  }

  addTag(id: string, title: string, type = 'l') {
    this.#load({ items: [], tags: [{ id: padId(id), title, type }] });
    return padId(id);
  }

  row(id: string) {
    const row = this.#db.query('SELECT * FROM item WHERE hex(id) = ?').get(id);
    if (!row) throw new Error(`No row ${id}`);
    return row as Values;
  }

  #load({ items, tags }: ImportDocument) {
    tags.forEach((tag) => this.#replace('tag', tag));
    items.forEach(({ tags: tagIds = [], ...item }) => {
      // REPLACE on purpose: real imports wipe every column the document leaves out.
      this.#replace('item', item);
      this.#db.run('DELETE FROM tagitem WHERE hex(item_id) = ?', [item.id as string]);
      (tagIds as string[]).forEach((tagId) =>
        this.#db.run('INSERT INTO tagitem VALUES (unhex(?), unhex(?))', [tagId, item.id as string]),
      );
    });
  }

  #replace(table: string, values: Values) {
    const columns = Object.keys(values);
    const marks = columns.map((column) => (ID_COLUMNS.has(column) ? 'unhex(?)' : '?'));
    const bindings = Object.values(values).map((value) =>
      value !== null && typeof value === 'object' ? JSON.stringify(value) : value,
    );
    this.#db.run(
      `REPLACE INTO ${table} (${columns.join()}) VALUES (${marks.join()})`,
      bindings as SQLQueryBindings[],
    );
  }
}
