"""Read-only access to Everdo's SQLite file.

The developer endorses reading it while the app runs and warns against writing to it:
https://forum.everdo.net/t/read-only-api-features/2006
"""

import json
import sqlite3
from collections.abc import Generator
from contextlib import contextmanager
from datetime import tzinfo
from pathlib import Path
from typing import Any

from everdo_mcp.dates import to_iso_date, to_iso_datetime
from everdo_mcp.errors import DatabaseUnavailableError, EverdoError
from everdo_mcp.model import ENERGY_NAMES, TAG_TYPE_NAMES, TYPE_NAMES, View, list_name

Row = dict[str, Any]

BUSY_TIMEOUT_SECONDS = 5.0
NOTE_PREVIEW_CHARS = 280
MIN_ID_PREFIX = 4

OPEN = "i.completed_on IS NULL AND i.list NOT IN ('d', 'r')"
# Everdo shows only the first N open actions of a project that has num_parallel_actions = N.
AVAILABLE_IN_PROJECT = """(p.num_parallel_actions IS NULL OR p.num_parallel_actions > (
    SELECT count(*) FROM item s
    WHERE s.parent_id = i.parent_id AND s.id != i.id AND s.type = 'a' AND s.list = 'a'
      AND s.completed_on IS NULL
      AND (ifnull(s.position_child, 1e9), s.created_on, s.id)
        < (ifnull(i.position_child, 1e9), i.created_on, i.id)))"""
VIEWS: dict[str, str] = {
    "inbox": f"{OPEN} AND i.list = 'i'",
    "next": f"""{OPEN} AND i.type = 'a' AND i.list = 'a'
        AND (p.id IS NULL OR (p.list = 'a' AND p.completed_on IS NULL))
        AND {AVAILABLE_IN_PROJECT}""",
    "waiting": f"{OPEN} AND i.list = 'w'",
    "scheduled": f"{OPEN} AND i.list = 's'",
    "someday": f"{OPEN} AND i.list = 'm'",
    "focus": f"{OPEN} AND i.is_focused = 1",
    "projects": f"{OPEN} AND i.type = 'p' AND i.list = 'a'",
    "notebooks": f"{OPEN} AND i.type = 'l'",
    "done": "i.completed_on IS NOT NULL AND i.list != 'd'",
    "trash": "i.list = 'd'",
    "all": OPEN,
}
ORDER = {
    "done": "i.completed_on DESC",
    "scheduled": "i.start_date",
    "focus": "ifnull(i.position_focus, 1e9), i.created_on",
}
DEFAULT_ORDER = "ifnull(i.position_child, 1e9), ifnull(i.position_global, 1e9), i.created_on"


class EverdoDatabase:
    def __init__(self, path: Path, timezone: tzinfo | None = None) -> None:
        self._path = path
        self._timezone = timezone

    @contextmanager
    def _connect(self) -> Generator[sqlite3.Connection]:
        try:
            db = sqlite3.connect(
                f"{self._path.absolute().as_uri()}?mode=ro", uri=True, timeout=BUSY_TIMEOUT_SECONDS
            )
            db.row_factory = sqlite3.Row
            try:
                yield db
            finally:
                db.close()
        except sqlite3.OperationalError as error:
            raise DatabaseUnavailableError(
                f"Cannot read Everdo's database at {self._path}: {error}. Is Everdo running?"
            ) from error

    def rows(self, ids: list[str]) -> dict[str, Row]:
        """Every column of each item, plus `tags`: exactly what an import must send back."""
        found = {}
        with self._connect() as db:
            for item_id in ids:
                key = bytes.fromhex(item_id)
                row = db.execute("SELECT * FROM item WHERE id = ?", (key,)).fetchone()
                if row is not None:
                    tags = db.execute("SELECT tag_id FROM tagitem WHERE item_id = ?", (key,))
                    found[item_id] = {**dict(row), "tags": [_hex(t[0]) for t in tags]}
        return found

    def item_columns(self) -> set[str]:
        with self._connect() as db:
            return {row["name"] for row in db.execute("PRAGMA table_info(item)")}

    def resolve_id(self, reference: str) -> str:
        prefix = reference.replace("-", "").strip().upper()
        if len(prefix) < MIN_ID_PREFIX or not all(c in "0123456789ABCDEF" for c in prefix):
            raise EverdoError(f"Invalid item id {reference!r}: expected hex characters")
        with self._connect() as db:
            query = "SELECT hex(id) FROM item WHERE hex(id) LIKE ? LIMIT 2"
            matches = [row[0] for row in db.execute(query, (f"{prefix}%",))]
        if not matches:
            raise EverdoError(f"No item with id {reference!r}")
        if len(matches) > 1:
            raise EverdoError(f"Id {reference!r} is ambiguous; use more characters")
        return matches[0]

    def tags(self) -> list[dict[str, str]]:
        with self._connect() as db:
            rows = db.execute("SELECT id, title, type FROM tag ORDER BY type, title").fetchall()
        return [
            {"id": _hex(r["id"]), "title": r["title"], "type": TAG_TYPE_NAMES[r["type"]]}
            for r in rows
        ]

    def last_sync(self) -> int | None:
        with self._connect() as db:
            return db.execute("SELECT max(ts) FROM sync_history").fetchone()[0]

    def get(self, item_id: str) -> dict[str, Any]:
        with self._connect() as db:
            item = self._describe(db, self._select(db, "i.id = ?", [bytes.fromhex(item_id)])[0])
            children = self._select(
                db, "i.parent_id = ? AND i.list != 'd'", [bytes.fromhex(item_id)], DEFAULT_ORDER
            )
            if children:
                item["children"] = [self._describe(db, c, preview=True) for c in children]
        return item

    def list_items(
        self,
        view: View,
        project: str | None,
        tag: str | None,
        query: str | None,
        limit: int,
        offset: int,
    ) -> dict[str, Any]:
        where, params = [VIEWS[view]], []
        with self._connect() as db:
            if project is not None:
                where.append("i.parent_id = ?")
                params.append(self._find_parent(db, project))
            if tag is not None:
                tag_id = self._find_tag(db, tag)
                where.append(
                    "(i.contact_id = ? OR EXISTS "
                    "(SELECT 1 FROM tagitem ti WHERE ti.item_id = i.id AND ti.tag_id = ?))"
                )
                params += [tag_id, tag_id]
            if query:
                escaped = query.replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_")
                where.append(r"(i.title LIKE ? ESCAPE '\' OR i.note LIKE ? ESCAPE '\')")
                params += [f"%{escaped}%"] * 2
            matching = self._select(db, " AND ".join(where), params, ORDER.get(view, DEFAULT_ORDER))
            page = matching[offset : offset + limit]
            return {
                "total": len(matching),
                "items": [self._describe(db, row, preview=True) for row in page],
            }

    @staticmethod
    def _select(
        db: sqlite3.Connection, where: str, params: list[Any], order: str = "i.id"
    ) -> list[sqlite3.Row]:
        return db.execute(
            f"""SELECT i.*, p.title AS parent_title, c.title AS contact_title
                FROM item i
                LEFT JOIN item p ON p.id = i.parent_id
                LEFT JOIN tag c ON c.id = i.contact_id
                WHERE {where} ORDER BY {order}, i.id""",
            params,
        ).fetchall()

    @staticmethod
    def _find_parent(db: sqlite3.Connection, reference: str) -> bytes:
        rows = db.execute(
            """SELECT id, title FROM item WHERE type IN ('p', 'l') AND list != 'd'
               AND (hex(id) = upper(?1) OR title = ?1 COLLATE NOCASE)""",
            (reference,),
        ).fetchall()
        if not rows:
            raise EverdoError(f"No project or notebook with id or title {reference!r}")
        if len(rows) > 1:
            ids = ", ".join(_hex(row["id"]) for row in rows)
            raise EverdoError(f"Several projects are titled {reference!r}; use an id: {ids}")
        return rows[0]["id"]

    @staticmethod
    def _find_tag(db: sqlite3.Connection, title: str) -> bytes:
        query = "SELECT id FROM tag WHERE title = ? COLLATE NOCASE"
        row = db.execute(query, (title,)).fetchone()
        if row is None:
            raise EverdoError(f"No tag titled {title!r}; use list_tags to see them")
        return row["id"]

    def _describe(
        self, db: sqlite3.Connection, row: sqlite3.Row, preview: bool = False
    ) -> dict[str, Any]:
        """The model-facing shape. Empty fields are dropped to keep responses small."""
        tags = db.execute(
            """SELECT t.title FROM tagitem ti JOIN tag t ON t.id = ti.tag_id
               WHERE ti.item_id = ? ORDER BY t.title""",
            (row["id"],),
        )
        note = row["note"]
        truncated = preview and note is not None and len(note) > NOTE_PREVIEW_CHARS
        item = {
            "id": _hex(row["id"]),
            "title": row["title"],
            "type": TYPE_NAMES[row["type"]],
            "list": list_name(row["list"], row["type"]),
            "note": note[:NOTE_PREVIEW_CHARS] if truncated else note,
            "note_truncated": truncated,
            "parent": row["parent_id"]
            and {"id": _hex(row["parent_id"]), "title": row["parent_title"]},
            "tags": [t["title"] for t in tags],
            "waiting_for": row["contact_title"],
            "focused": bool(row["is_focused"]),
            "sequential": row["num_parallel_actions"] == 1,
            "due_date": self._date(row["due_date"]),
            "start_date": self._date(row["start_date"]),
            "repeats": row["schedule"] and json.loads(row["schedule"]),
            "time_minutes": row["time"],
            "energy": ENERGY_NAMES.get(row["energy"]),
            "completed_on": row["completed_on"]
            and to_iso_datetime(row["completed_on"], self._timezone),
        }
        return {key: value for key, value in item.items() if value}

    def _date(self, epoch: int | None) -> str | None:
        return None if epoch is None else to_iso_date(epoch, self._timezone)


def _hex(value: bytes) -> str:
    return value.hex().upper()
