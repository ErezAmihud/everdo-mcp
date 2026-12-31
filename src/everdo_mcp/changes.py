"""Builds documents for Everdo's JSON import.

Three measured properties of the import drive this module (docs/how-it-works.md):
  * it replaces the whole row, so every column we do not send is wiped;
  * incremental sync skips items whose changed_ts precedes a peer's last sync;
  * conflicts are resolved per field, by the newest `<field>_ts`.
"""

import json
from typing import Any

# Peers sync every ~5 s. Dating changed_ts slightly ahead guarantees that each connected peer
# has at least one sync tick that still sees the item as new. Field timestamps stay truthful,
# so conflict resolution is unaffected.
SYNC_MARGIN_SECONDS = 15


def import_item(
    row: dict[str, Any], changes: dict[str, Any], columns: set[str], now: int
) -> dict[str, Any]:
    item = {**row, **changes}
    for field in changes:
        stamp = "tags_changed_ts" if field == "tags" else f"{field}_ts"
        if stamp in columns:
            item[stamp] = now
    item = {key: _to_json(value) for key, value in item.items()}
    if isinstance(item.get("schedule"), str):
        item["schedule"] = json.loads(item["schedule"])
    # Items without a sync_id never replicate; Everdo's developer advises using the id.
    item["sync_id"] = item.get("sync_id") or item["id"]
    item["changed_ts"] = now + SYNC_MARGIN_SECONDS
    return item


def import_tag(tag_id: str, title: str, type_code: str, now: int) -> dict[str, Any]:
    return {
        "id": tag_id,
        "title": title,
        "type": type_code,
        "color": None,
        "created_on": now,
        "changed_ts": now + SYNC_MARGIN_SECONDS,
    }


def _to_json(value: Any) -> Any:
    return value.hex().upper() if isinstance(value, bytes) else value
