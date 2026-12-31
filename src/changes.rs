//! Builds documents for Everdo's JSON import.
//!
//! Three measured properties of the import drive this module (docs/how-it-works.md):
//!   - it replaces the whole row, so every column we do not send is wiped;
//!   - incremental sync skips items whose changed_ts precedes a peer's last sync;
//!   - conflicts are resolved per field, by the newest `<field>_ts`.

use std::collections::HashSet;

use anyhow::{Context, Result};
use serde_json::{Map, Value, json};
use uuid::Uuid;

/// Named values of an item. Ids are upper-case hex, as in Everdo's own exports.
pub type Fields = Map<String, Value>;

// Peers sync every ~5 s. Dating changed_ts slightly ahead guarantees that each connected peer
// has at least one sync tick that still sees the item as new. Field timestamps stay truthful,
// so conflict resolution is unaffected.
const SYNC_MARGIN_SECONDS: i64 = 15;

pub fn new_id() -> String {
    format!("{:X}", Uuid::new_v4().simple())
}

pub fn import_item(
    row: &Fields,
    changes: &Fields,
    columns: &HashSet<String>,
    now: i64,
) -> Result<Fields> {
    let mut item = row.clone();
    item.extend(changes.clone());
    for field in changes.keys() {
        let stamp = if field == "tags" { "tags_changed_ts".into() } else { format!("{field}_ts") };
        if columns.contains(&stamp) {
            item.insert(stamp, now.into());
        }
    }
    let schedule = match text(row, "schedule") {
        Some(schedule) => serde_json::from_str(schedule).context("Unreadable repeat schedule")?,
        None => Value::Null,
    };
    item.insert("schedule".into(), schedule);
    // Items without a sync_id never replicate; Everdo's developer advises using the id.
    if text(&item, "sync_id").is_none() {
        item.insert("sync_id".into(), row["id"].clone());
    }
    item.insert("changed_ts".into(), (now + SYNC_MARGIN_SECONDS).into());
    Ok(item)
}

pub fn import_tag(id: &str, title: &str, type_code: &str, now: i64) -> Value {
    json!({
        "id": id,
        "title": title,
        "type": type_code,
        "color": null,
        "created_on": now,
        "changed_ts": now + SYNC_MARGIN_SECONDS,
    })
}

/// A non-empty text value.
pub fn text<'a>(fields: &'a Fields, name: &str) -> Option<&'a str> {
    fields.get(name)?.as_str().filter(|value| !value.is_empty())
}

/// A non-zero number: Everdo treats 0 like an absent value.
pub fn number(fields: &Fields, name: &str) -> Option<i64> {
    fields.get(name)?.as_i64().filter(|value| *value != 0)
}
