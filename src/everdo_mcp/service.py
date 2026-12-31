"""GTD operations, independent of MCP and of how Everdo is driven."""

import fcntl
import logging
import time
import uuid
from collections.abc import Callable, Generator
from contextlib import contextmanager
from datetime import tzinfo
from pathlib import Path
from typing import Any, Protocol

from everdo_mcp.changes import import_item, import_tag
from everdo_mcp.database import EverdoDatabase, Row
from everdo_mcp.dates import to_epoch
from everdo_mcp.errors import EverdoError, WriteNotConfirmedError
from everdo_mcp.model import (
    ENERGY_CODES,
    LIST_CODES,
    TYPE_CODES,
    TYPE_NAMES,
    ItemFields,
    ItemUpdate,
    NewItem,
    View,
)

logger = logging.getLogger(__name__)

Changes = dict[str, dict[str, Any]]
PARENT_TYPE = {"a": "p", "n": "l"}
CLEAR_COLUMNS = {
    "note": "note",
    "due_date": "due_date",
    "start_date": "start_date",
    "time_minutes": "time",
    "energy": "energy",
    "parent_id": "parent_id",
    "tags": "tags",
    "waiting_for": "contact_id",
}
CONFIRM_POLL_SECONDS = 0.1


class JsonImporter(Protocol):
    def run(self, build: Callable[[], dict[str, Any]], confirm: Callable[[], None]) -> None:
        """Import the document returned by `build`, calling it as late as possible.

        `confirm` returns once Everdo has stored the document, or raises.
        """


class Inbox(Protocol):
    def add(self, title: str, note: str | None, focused: bool) -> str:
        """Create an inbox item and return its id."""


class EverdoService:
    def __init__(
        self,
        database: EverdoDatabase,
        importer: JsonImporter,
        inbox: Inbox,
        lock_path: Path,
        timezone: tzinfo | None = None,
        clock: Callable[[], float] = time.time,
        confirm_timeout: float = 15.0,
    ) -> None:
        self._database = database
        self._importer = importer
        self._inbox = inbox
        self._lock_path = lock_path
        self._timezone = timezone
        self._clock = clock
        self._confirm_timeout = confirm_timeout

    # Reads

    def list_items(
        self,
        view: View,
        project: str | None = None,
        tag: str | None = None,
        query: str | None = None,
        limit: int = 50,
        offset: int = 0,
    ) -> dict[str, Any]:
        return self._database.list_items(view, project, tag, query, limit, offset)

    def get(self, item_id: str) -> dict[str, Any]:
        return self._database.get(self._database.resolve_id(item_id))

    def tags(self) -> list[dict[str, str]]:
        return self._database.tags()

    def last_sync(self) -> int | None:
        return self._database.last_sync()

    # Writes

    def capture(self, title: str, note: str | None, focused: bool) -> dict[str, Any]:
        return self._database.get(self._inbox.add(title, note, focused))

    def create(
        self, items: list[NewItem], create_missing_tags: bool = False
    ) -> list[dict[str, Any]]:
        tags = _TagResolver(self._database.tags(), create_missing_tags)
        now = int(self._clock())
        new_rows: dict[str, Row] = {}
        changes: Changes = {}
        for index, item in enumerate(items):
            item_id = _new_id()
            type_code = TYPE_CODES[item.type]
            new_rows[item_id] = {
                "id": bytes.fromhex(item_id),
                "type": type_code,
                "list": "i" if type_code == "a" else "a",
                # Everdo orders siblings by creation time, in whole seconds.
                "created_on": now - (len(items) - 1 - index),
                "is_focused": 0,
                "num_parallel_actions": 1 if type_code == "p" else None,
                "tags": [],
            }
            changes[item_id] = {"title": item.title, **self._field_changes(item, tags)}
        return self._write(changes, tags, new_rows)

    def update(
        self, updates: list[ItemUpdate], create_missing_tags: bool = False
    ) -> list[dict[str, Any]]:
        tags = _TagResolver(self._database.tags(), create_missing_tags)
        changes: Changes = {}
        for update in updates:
            fields: dict[str, Any] = {
                CLEAR_COLUMNS[name]: [] if name == "tags" else None for name in update.clear
            }
            if update.title is not None:
                fields["title"] = update.title
            fields.update(self._field_changes(update, tags))
            if not fields:
                raise EverdoError(f"Update for {update.id!r} has nothing to change")
            changes.setdefault(self._database.resolve_id(update.id), {}).update(fields)
        return self._write(changes, tags)

    def set_completed(self, ids: list[str], completed: bool) -> list[dict[str, Any]]:
        resolved = [self._database.resolve_id(item_id) for item_id in ids]
        changes: Changes = {}
        for item_id, row in self._database.rows(resolved).items():
            if completed and row["schedule"]:
                raise EverdoError(
                    f"{row['title']!r} is a repeating template; complete one of the actions it "
                    "creates, or trash the template to stop repeating"
                )
            changes[item_id] = {"completed_on": int(self._clock()) if completed else None}
            if not completed and row["list"] == "r":
                changes[item_id]["list"] = "a"
        return self._write(changes)

    def trash(self, ids: list[str]) -> list[dict[str, Any]]:
        return self._write({self._database.resolve_id(item_id): {"list": "d"} for item_id in ids})

    # Internals

    def _field_changes(self, item: ItemFields, tags: "_TagResolver") -> dict[str, Any]:
        changes: dict[str, Any] = {}
        if item.waiting_for is not None:
            changes |= {"contact_id": tags.resolve(item.waiting_for, "contact"), "list": "w"}
        if item.start_date is not None:
            changes |= {"start_date": to_epoch(item.start_date, self._timezone), "list": "s"}
        if item.list is not None:
            changes["list"] = LIST_CODES[item.list]
        if item.note is not None:
            changes["note"] = item.note
        if item.parent_id is not None:
            changes["parent_id"] = bytes.fromhex(self._database.resolve_id(item.parent_id))
        if item.tags is not None:
            changes["tags"] = [tags.resolve(title, "label").hex().upper() for title in item.tags]
        if item.due_date is not None:
            changes["due_date"] = to_epoch(item.due_date, self._timezone)
        if item.time_minutes is not None:
            changes["time"] = item.time_minutes
        if item.energy is not None:
            changes["energy"] = ENERGY_CODES[item.energy]
        if item.focused is not None:
            changes["is_focused"] = int(item.focused)
        if item.sequential is not None:
            changes["num_parallel_actions"] = 1 if item.sequential else None
        return changes

    def _write(
        self,
        changes: Changes,
        tags: "_TagResolver | None" = None,
        new_rows: dict[str, Row] | None = None,
    ) -> list[dict[str, Any]]:
        new_rows = new_rows or {}
        columns = self._database.item_columns()

        def current_rows() -> dict[str, Row]:
            return new_rows | self._database.rows(list(changes))

        def build() -> dict[str, Any]:
            # Read again here: another computer's edit may have synced in while the import
            # dialog was opening, and a stale snapshot would silently revert it.
            now = int(self._clock())
            rows = current_rows()
            return {
                "items": [
                    import_item(rows[item_id], fields, columns, now)
                    for item_id, fields in changes.items()
                ],
                "tags": tags.new_tag_documents(now) if tags else [],
            }

        self._validate({k: {**row, **changes[k]} for k, row in current_rows().items()})
        with self._exclusive():
            self._importer.run(build, lambda: self._confirm(changes, new_rows))
        logger.info("Wrote %d item(s): %s", len(changes), ", ".join(changes))
        return [self._database.get(item_id) for item_id in changes]

    def _validate(self, rows: dict[str, Row]) -> None:
        """The import accepts inconsistent data and corrupts lists later, so check first."""
        parent_ids = {
            row["parent_id"].hex().upper() for row in rows.values() if row.get("parent_id")
        }
        parents = self._database.rows(list(parent_ids))
        for row in rows.values():
            title, type_code = row["title"], row["type"]
            if row["list"] == "i" and type_code != "a":
                raise EverdoError(f"{title!r}: only actions can be in the inbox")
            if row["list"] == "s" and not (row.get("start_date") or row.get("schedule")):
                raise EverdoError(f"{title!r}: scheduled items need a start_date")
            if row["list"] == "r" and not row.get("completed_on"):
                raise EverdoError(f"{title!r}: only completed items can be archived")
            if row.get("num_parallel_actions") and type_code != "p":
                raise EverdoError(f"{title!r}: only a project can be sequential")
            if row.get("parent_id"):
                parent = parents.get(row["parent_id"].hex().upper())
                expected = PARENT_TYPE.get(type_code)
                if parent is None or parent["type"] != expected:
                    raise EverdoError(
                        f"{title!r}: parent_id must be a {TYPE_NAMES[expected]}"
                        if expected
                        else f"{title!r}: a {TYPE_NAMES[type_code]} cannot have a parent"
                    )

    def _confirm(self, changes: Changes, new_rows: dict[str, Row]) -> None:
        deadline = time.monotonic() + self._confirm_timeout
        while True:
            rows = self._database.rows(list(changes))
            missing = [k for k, fields in changes.items() if not _matches(rows.get(k), fields)]
            if not missing:
                return
            if time.monotonic() >= deadline:
                hint = (
                    " Everdo's free version silently rejects imports beyond 5 projects;"
                    " complete or trash a project, or install a Pro key."
                    if any(row["type"] == "p" for row in new_rows.values())
                    else ""
                )
                raise WriteNotConfirmedError(
                    f"Everdo ran the import but these items do not show the change: {missing}."
                    + hint
                )
            time.sleep(CONFIRM_POLL_SECONDS)

    @contextmanager
    def _exclusive(self) -> Generator[None]:
        # Each MCP client starts its own process, and they all share a single Everdo window.
        with self._lock_path.open("w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            yield


class _TagResolver:
    """Maps tag titles to ids, collecting the ones that must be created with the import."""

    def __init__(self, tags: list[dict[str, str]], create_missing: bool) -> None:
        self._tags = list(tags)
        self._create_missing = create_missing
        self._new: list[tuple[str, str, str]] = []

    def resolve(self, title: str, kind: str) -> bytes:
        wants_contact = kind == "contact"
        for tag in self._tags:
            same_kind = (tag["type"] == "contact") == wants_contact
            if same_kind and tag["title"].casefold() == title.casefold():
                return bytes.fromhex(tag["id"])
        if not self._create_missing:
            raise EverdoError(
                f"No {kind} titled {title!r}. Check list_tags, or pass create_missing_tags=true"
            )
        tag_id = _new_id()
        self._tags.append({"id": tag_id, "title": title, "type": kind})
        self._new.append((tag_id, title, "c" if wants_contact else "l"))
        return bytes.fromhex(tag_id)

    def new_tag_documents(self, now: int) -> list[dict[str, Any]]:
        return [import_tag(*tag, now=now) for tag in self._new]


def _matches(row: Row | None, fields: dict[str, Any]) -> bool:
    if row is None:
        return False
    return all(
        sorted(row["tags"]) == sorted(set(value)) if key == "tags" else row[key] == value
        for key, value in fields.items()
    )


def _new_id() -> str:
    return uuid.uuid4().hex.upper()
