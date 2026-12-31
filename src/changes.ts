/**
 * Builds documents for Everdo's JSON import.
 *
 * Three measured properties of the import drive this module (docs/how-it-works.md):
 *   - it replaces the whole row, so every column we do not send is wiped;
 *   - incremental sync skips items whose changed_ts precedes a peer's last sync;
 *   - conflicts are resolved per field, by the newest `<field>_ts`.
 */

/** Ids are upper-case hex, as in Everdo's own exports. */
export const newId = () => crypto.randomUUID().replaceAll('-', '').toUpperCase();

export type Fields = Record<string, unknown>;

export interface ImportDocument {
  items: Fields[];
  tags: Fields[];
}

// Peers sync every ~5 s. Dating changed_ts slightly ahead guarantees that each connected peer
// has at least one sync tick that still sees the item as new. Field timestamps stay truthful,
// so conflict resolution is unaffected.
const SYNC_MARGIN_SECONDS = 15;

export function importItem(row: Fields, changes: Fields, columns: Set<string>, now: number) {
  const stamps = Object.keys(changes)
    .map((field) => (field === 'tags' ? 'tags_changed_ts' : `${field}_ts`))
    .filter((stamp) => columns.has(stamp));
  return {
    ...row,
    ...changes,
    ...Object.fromEntries(stamps.map((stamp) => [stamp, now])),
    schedule: typeof row.schedule === 'string' ? JSON.parse(row.schedule) : null,
    // Items without a sync_id never replicate; Everdo's developer advises using the id.
    sync_id: row.sync_id || row.id,
    changed_ts: now + SYNC_MARGIN_SECONDS,
  };
}

export function importTag(id: string, title: string, type: string, now: number) {
  return { id, title, type, color: null, created_on: now, changed_ts: now + SYNC_MARGIN_SECONDS };
}
