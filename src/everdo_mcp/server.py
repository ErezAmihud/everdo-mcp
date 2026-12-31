"""MCP tools. Thin wrappers: behaviour lives in `service`."""

import functools
import logging
import os
import sys
import time
from collections.abc import Callable
from importlib.metadata import version
from pathlib import Path
from typing import Annotated, Any

from pydantic import Field

from everdo_mcp.api import EverdoApi
from everdo_mcp.database import EverdoDatabase
from everdo_mcp.errors import EverdoError
from everdo_mcp.importer import HeadlessImporter
from everdo_mcp.model import ItemUpdate, NewItem, View
from everdo_mcp.protocol import StdioServer, ToolError
from everdo_mcp.service import EverdoService

logger = logging.getLogger(__name__)

INSTRUCTIONS = """Manages the user's Everdo GTD lists. Changes sync to their other computers
within seconds, and edits made there show up here. Use `capture` for quick inbox items. Other
writes take about 3 seconds per call however many items they carry, so batch them."""

READ = {"readOnlyHint": True, "openWorldHint": False}
ADD = {"readOnlyHint": False, "destructiveHint": False, "openWorldHint": False}
EDIT = {
    "readOnlyHint": False,
    "destructiveHint": True,
    "idempotentHint": True,
    "openWorldHint": False,
}
Ids = Annotated[list[str], Field(min_length=1, description="Item ids or unambiguous prefixes")]
CreateMissingTags = Annotated[
    bool, Field(description="Create unknown tags and contacts instead of failing")
]


def build_server(service: EverdoService, sync_mode: str) -> StdioServer:
    server = StdioServer("everdo", version("everdo-mcp"), INSTRUCTIONS)

    def tool(annotations: dict[str, bool]) -> Callable[[Callable[..., Any]], None]:
        def register(function: Callable[..., Any]) -> None:
            @functools.wraps(function)
            def guarded(*args: Any, **kwargs: Any) -> Any:
                try:
                    return function(*args, **kwargs)
                except EverdoError as error:
                    logger.exception("%s failed", function.__name__)
                    raise ToolError(str(error)) from error

            server.tool(annotations)(guarded)

        return register

    @tool(READ)
    def list_items(
        view: View = "next",
        project: Annotated[str | None, Field(description="Project/notebook id or title")] = None,
        tag: Annotated[str | None, Field(description="Tag or contact title")] = None,
        query: Annotated[str | None, Field(description="Text in the title or note")] = None,
        limit: Annotated[int, Field(ge=1, le=500)] = 50,
        offset: Annotated[int, Field(ge=0)] = 0,
    ) -> dict[str, Any]:
        """List items in a view. "next" matches Everdo's Next list; "all" is every open item."""
        return service.list_items(view, project, tag, query, limit, offset)

    @tool(READ)
    def get_item(id: str) -> dict[str, Any]:
        """Get one item with its full note and, for projects and notebooks, its children."""
        return service.get(id)

    @tool(READ)
    def list_tags() -> list[dict[str, str]]:
        """List all areas, labels and contacts."""
        return service.tags()

    @tool(READ)
    def sync_status() -> dict[str, Any]:
        """Tell when Everdo last synced with another computer."""
        last = service.last_sync()
        return {
            "mode": sync_mode,
            "seconds_since_last_sync": None if last is None else max(0, int(time.time()) - last),
        }

    @tool(ADD)
    def capture(title: str, note: str | None = None, focused: bool = False) -> dict[str, Any]:
        """Quickly add an action to the inbox."""
        return service.capture(title, note, focused)

    @tool(ADD)
    def create_items(
        items: Annotated[list[NewItem], Field(min_length=1)],
        create_missing_tags: CreateMissingTags = False,
    ) -> list[dict[str, Any]]:
        """Create actions, projects, notebooks or notes. Actions default to the inbox."""
        return service.create(items, create_missing_tags)

    @tool(EDIT)
    def update_items(
        updates: Annotated[list[ItemUpdate], Field(min_length=1)],
        create_missing_tags: CreateMissingTags = False,
    ) -> list[dict[str, Any]]:
        """Edit or move items. Omitted fields stay unchanged; use `clear` to empty fields."""
        return service.update(updates, create_missing_tags)

    @tool(EDIT)
    def complete_items(ids: Ids, completed: bool = True) -> list[dict[str, Any]]:
        """Mark items done, or reopen them with completed=false."""
        return service.set_completed(ids, completed)

    @tool(EDIT)
    def trash_items(ids: Ids) -> list[dict[str, Any]]:
        """Move items to Everdo's trash. Restore with update_items by setting `list`."""
        return service.trash(ids)

    return server


def main() -> None:
    # stdout carries the MCP protocol, so logs must go to stderr.
    logging.basicConfig(
        level=os.environ.get("EVERDO_MCP_LOG_LEVEL", "INFO"),
        stream=sys.stderr,
        format="%(asctime)s %(levelname)s %(name)s: %(message)s",
    )
    data_dir = Path(os.environ.get("EVERDO_DATA_DIR", "/data"))
    work_dir = Path(os.environ.get("EVERDO_WORK_DIR", "/tmp"))
    key = os.environ.get("EVERDO_API_KEY")
    if not key:
        sys.exit("everdo-mcp: EVERDO_API_KEY is not set")
    service = EverdoService(
        database=EverdoDatabase(data_dir / "db"),
        importer=HeadlessImporter(
            devtools_url=os.environ.get("EVERDO_DEVTOOLS_URL", "http://127.0.0.1:9222"),
            display=os.environ.get("DISPLAY", ":9"),
            document_path=work_dir / "everdo-import.json",
        ),
        inbox=EverdoApi(os.environ.get("EVERDO_API_URL", "https://localhost:11111"), key),
        lock_path=work_dir / "everdo-mcp.lock",
    )
    build_server(service, os.environ.get("EVERDO_SYNC_MODE") or "server").run()


if __name__ == "__main__":
    main()
