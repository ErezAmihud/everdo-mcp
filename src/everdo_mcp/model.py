"""Vocabulary shared by the tools, and its mapping to Everdo's documented JSON codes.

Codes: https://everdo.net/docs/advanced/json
"""

from typing import Literal

from pydantic import BaseModel, ConfigDict, Field

ItemTypeName = Literal["action", "project", "notebook", "note"]
ListName = Literal["inbox", "next", "active", "waiting", "scheduled", "someday", "trash", "archive"]
View = Literal[
    "inbox",
    "next",
    "waiting",
    "scheduled",
    "someday",
    "focus",
    "projects",
    "notebooks",
    "done",
    "trash",
    "all",
]
Energy = Literal["low", "medium", "high"]
Clearable = Literal[
    "note", "due_date", "start_date", "time_minutes", "energy", "parent_id", "tags", "waiting_for"
]

# Aliased here because ItemFields.list shadows the builtin inside the class bodies below.
TagTitles = list[str]
ClearList = list[Clearable]

TYPE_CODES: dict[str, str] = {"action": "a", "project": "p", "notebook": "l", "note": "n"}
TYPE_NAMES = {code: name for name, code in TYPE_CODES.items()}
LIST_CODES: dict[str, str] = {
    "inbox": "i",
    "next": "a",
    "active": "a",
    "waiting": "w",
    "scheduled": "s",
    "someday": "m",
    "trash": "d",
    "archive": "r",
}
ENERGY_CODES: dict[str, int] = {"low": 1, "medium": 2, "high": 3}
ENERGY_NAMES = {code: name for name, code in ENERGY_CODES.items()}
TAG_TYPE_NAMES = {"a": "area", "c": "contact", "l": "label"}


def list_name(list_code: str, type_code: str) -> str:
    if list_code == "a":
        return "next" if type_code == "a" else "active"
    return next(name for name, code in LIST_CODES.items() if code == list_code)


class ItemFields(BaseModel):
    model_config = ConfigDict(extra="forbid")

    note: str | None = Field(None, description="Markdown description")
    list: ListName | None = Field(
        None, description="'next' for actions; projects, notebooks and notes use 'active'"
    )
    parent_id: str | None = Field(None, description="Project id (actions) or notebook id (notes)")
    tags: TagTitles | None = Field(None, description="Tag titles. Replaces the whole tag list")
    waiting_for: str | None = Field(None, description="Contact name; moves the item to 'waiting'")
    due_date: str | None = Field(None, description="YYYY-MM-DD")
    start_date: str | None = Field(None, description="YYYY-MM-DD; moves the item to 'scheduled'")
    time_minutes: int | None = Field(None, ge=1, description="Time estimate")
    energy: Energy | None = None
    focused: bool | None = None
    sequential: bool | None = Field(
        None,
        description="Projects only: show one action at a time in Next. Default for new projects",
    )


class NewItem(ItemFields):
    title: str = Field(min_length=1, max_length=255)
    type: ItemTypeName = "action"


class ItemUpdate(ItemFields):
    """Fields left out stay unchanged. Use `clear` to empty a field."""

    id: str = Field(description="Item id, or an unambiguous prefix of one")
    title: str | None = Field(None, min_length=1, max_length=255)
    clear: ClearList = Field(default_factory=ClearList)
