"""An in-process stand-in for Everdo that reproduces the import behaviour measured on 1.11.15."""

import json
import sqlite3
from collections.abc import Callable
from pathlib import Path
from typing import Any

SCHEMA = (Path(__file__).parent / "everdo_schema.sql").read_text()
ID_COLUMNS = {"id", "parent_id", "contact_id", "recurrent_task_id"}


class FakeEverdo:
    def __init__(self, path: Path) -> None:
        self.path = path
        self.imports: list[dict[str, Any]] = []
        self.ignore_imports = False
        self.before_build: Callable[[], None] = lambda: None
        with self.connect() as db:
            db.executescript(SCHEMA)

    def connect(self) -> sqlite3.Connection:
        return sqlite3.connect(self.path)

    def run(self, build: Callable[[], dict[str, Any]], confirm: Callable[[], None]) -> None:
        """JsonImporter protocol."""
        self.before_build()
        document = json.loads(json.dumps(build()))
        self.imports.append(document)
        if not self.ignore_imports:
            self.load(document)
        confirm()

    def load(self, document: dict[str, Any]) -> None:
        with self.connect() as db:
            for tag in document["tags"]:
                self._replace(db, "tag", tag)
            for item in document["items"]:
                # REPLACE on purpose: real imports wipe every column the document leaves out.
                self._replace(db, "item", {k: v for k, v in item.items() if k != "tags"})
                item_id = bytes.fromhex(item["id"])
                db.execute("DELETE FROM tagitem WHERE item_id = ?", (item_id,))
                for tag_id in item.get("tags", []):
                    db.execute(
                        "INSERT INTO tagitem VALUES (?, ?)", (bytes.fromhex(tag_id), item_id)
                    )

    @staticmethod
    def _replace(db: sqlite3.Connection, table: str, values: dict[str, Any]) -> None:
        row = {}
        for key, value in values.items():
            if key in ID_COLUMNS:
                value = None if value is None else bytes.fromhex(value)
            elif isinstance(value, dict):
                value = json.dumps(value)
            row[key] = value
        columns = ", ".join(row)
        marks = ", ".join("?" * len(row))
        db.execute(f"REPLACE INTO {table} ({columns}) VALUES ({marks})", list(row.values()))

    def add_item(self, item_id: str, title: str, **fields: Any) -> str:
        item_id = item_id.ljust(32, "0").upper()
        defaults = {"type": "a", "list": "a", "created_on": 1_000, "is_focused": 0, "tags": []}
        self.load(
            {"items": [{"id": item_id, "title": title, **defaults, **fields}], "tags": []},
        )
        return item_id

    def add_tag(self, tag_id: str, title: str, kind: str = "l") -> str:
        tag_id = tag_id.ljust(32, "0").upper()
        self.load({"items": [], "tags": [{"id": tag_id, "title": title, "type": kind}]})
        return tag_id

    def row(self, item_id: str) -> dict[str, Any]:
        with self.connect() as db:
            db.row_factory = sqlite3.Row
            found = db.execute("SELECT * FROM item WHERE id = ?", (bytes.fromhex(item_id),))
            return dict(found.fetchone())
