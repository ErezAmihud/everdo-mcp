"""Runs Everdo's own "Import Data as JSON" menu command in a headless instance.

Import is the only documented way to edit existing items. It has no command-line or HTTP
equivalent, so the menu is clicked through Chromium's DevTools port and the native GTK file
dialog is answered with xdotool. Each step waits for its visible effect instead of sleeping,
and callers confirm the outcome in the database.

Networking modules are imported on first use: they take about 8 MB, and many sessions only read.
"""

from __future__ import annotations

import json
import logging
import subprocess
import time
from collections.abc import Callable, Generator
from contextlib import contextmanager
from pathlib import Path
from typing import TYPE_CHECKING, Any

from everdo_mcp.errors import ImportFailedError

if TYPE_CHECKING:
    import websocket

logger = logging.getLogger(__name__)

DIALOG_TITLE = "Import Everdo Json"
MENU_BUTTON = "#settings"
MENU_ENTRY = "Import Data as JSON"
SKIP_SYNC_OFFER = "Continue without sync"
ATTEMPTS = 3
# Generous, because it only delays failures and slow computers need it.
TIMEOUT_SECONDS = 15.0
POLL_SECONDS = 0.05
GTK_SETTLE_SECONDS = 0.3

# Both return the element's centre, or null while it is hidden or covered by a dialog.
_CENTRE = """
    if (!e || !e.getClientRects().length) return null;
    const b = e.getBoundingClientRect(), x = b.x + b.width / 2, y = b.y + b.height / 2;
    const top = document.elementFromPoint(x, y);
    return top && (e.contains(top) || top.contains(e)) ? [x, y] : null;
"""
FIND_SELECTOR = f"(s => {{ const e = document.querySelector(s); {_CENTRE} }})"
FIND_TEXT = f"""(t => {{
    const e = [...document.querySelectorAll('button, a, li, div, span')]
        .filter(e => e.textContent.trim() === t && e.getClientRects().length).pop();
    {_CENTRE} }})"""


class HeadlessImporter:
    def __init__(self, devtools_url: str, display: str, document_path: Path) -> None:
        self._devtools_url = devtools_url
        self._display = display
        self._document_path = document_path

    def run(self, build: Callable[[], dict[str, Any]], confirm: Callable[[], None]) -> None:
        try:
            self._import(build)
            # Everdo may read the file after its dialog closes, so keep it until then.
            confirm()
        finally:
            self._document_path.unlink(missing_ok=True)

    def _import(self, build: Callable[[], dict[str, Any]]) -> None:
        for attempt in range(1, ATTEMPTS + 1):
            try:
                self._attempt(build)
                return
            except ImportFailedError as error:
                # Retrying is safe: imports are upserts keyed by id.
                logger.warning("Import attempt %d/%d failed: %s", attempt, ATTEMPTS, error)
                if attempt == ATTEMPTS:
                    raise

    def _attempt(self, build: Callable[[], dict[str, Any]]) -> None:
        self._close_leftover_dialog()
        with self._page() as page:
            self._reach_main_window(page)
            page.click(FIND_SELECTOR, MENU_BUTTON)
            self._wait(lambda: page.find(FIND_TEXT, MENU_ENTRY), "the main menu to open")
            page.click(FIND_TEXT, MENU_ENTRY)
        self._wait(self._dialog_is_open, "the import dialog to open")
        time.sleep(GTK_SETTLE_SECONDS)
        # "/" makes GTK swap in its path field and drops keys typed meanwhile, so the path is
        # only typed once that field has had time to appear.
        self._xdotool("key", "slash")
        time.sleep(GTK_SETTLE_SECONDS)
        self._xdotool("key", "ctrl+a")
        self._xdotool("type", "--delay", "12", str(self._document_path))
        time.sleep(GTK_SETTLE_SECONDS)
        self._write_document(build())
        self._xdotool("key", "Return")
        self._wait(lambda: not self._dialog_is_open(), "Everdo to accept the file")

    def _write_document(self, document: dict[str, Any]) -> None:
        self._document_path.touch(mode=0o600)
        self._document_path.write_text(json.dumps(document))

    def _reach_main_window(self, page: _Page) -> None:
        """Dismiss first-run offers and stray dialogs until the menu button is clickable."""

        def ready() -> bool:
            if page.find(FIND_SELECTOR, MENU_BUTTON) and not page.find(FIND_TEXT, MENU_ENTRY):
                return True
            if page.find(FIND_TEXT, SKIP_SYNC_OFFER):
                page.click(FIND_TEXT, SKIP_SYNC_OFFER)
            else:
                page.press_escape()
            time.sleep(GTK_SETTLE_SECONDS)
            return False

        self._wait(ready, "Everdo's main window")

    def _close_leftover_dialog(self) -> None:
        def closed() -> bool:
            if not self._dialog_is_open():
                return True
            self._xdotool("key", "Escape")
            time.sleep(GTK_SETTLE_SECONDS)
            return False

        self._wait(closed, "a leftover import dialog to close")

    def _dialog_is_open(self) -> bool:
        # xdotool exits with 1 when nothing matches, so this call is not checked.
        found = self._run_xdotool("search", "--onlyvisible", "--name", DIALOG_TITLE)
        return bool(found.stdout.strip())

    def _xdotool(self, *arguments: str) -> None:
        result = self._run_xdotool(*arguments)
        if result.returncode != 0:
            raise ImportFailedError(f"xdotool {arguments[0]} failed: {result.stderr.strip()}")

    def _run_xdotool(self, *arguments: str) -> subprocess.CompletedProcess[str]:
        try:
            return subprocess.run(
                ["xdotool", *arguments],
                env={"DISPLAY": self._display, "PATH": "/usr/local/bin:/usr/bin:/bin"},
                capture_output=True,
                text=True,
                timeout=TIMEOUT_SECONDS,
            )
        except (OSError, subprocess.TimeoutExpired) as error:
            raise ImportFailedError(f"Cannot run xdotool: {error}") from error

    @staticmethod
    def _wait(condition: Callable[[], Any], description: str) -> None:
        deadline = time.monotonic() + TIMEOUT_SECONDS
        while not condition():
            if time.monotonic() >= deadline:
                raise ImportFailedError(f"Timed out waiting for {description}")
            time.sleep(POLL_SECONDS)

    @contextmanager
    def _page(self) -> Generator[_Page]:
        import urllib.request

        import websocket

        try:
            with urllib.request.urlopen(
                f"{self._devtools_url}/json/list", timeout=TIMEOUT_SECONDS
            ) as response:
                pages = json.load(response)
            url = next(p["webSocketDebuggerUrl"] for p in pages if p["url"].endswith("/index.html"))
            socket = websocket.create_connection(url, timeout=TIMEOUT_SECONDS, suppress_origin=True)
        except (OSError, ValueError, StopIteration, websocket.WebSocketException) as error:
            raise ImportFailedError(f"Cannot reach Everdo's window: {error!r}") from error
        try:
            yield _Page(socket)
        except (OSError, websocket.WebSocketException) as error:
            raise ImportFailedError(f"Lost contact with Everdo's window: {error!r}") from error
        finally:
            socket.close()


class _Page:
    """The few DevTools commands needed to click visible elements."""

    def __init__(self, socket: websocket.WebSocket) -> None:
        self._socket = socket
        self._last_id = 0

    def find(self, finder: str, argument: str) -> list[float] | None:
        expression = f"{finder}({json.dumps(argument)})"
        result = self._send("Runtime.evaluate", expression=expression, returnByValue=True)
        return result["result"].get("value")

    def click(self, finder: str, argument: str) -> None:
        position = self.find(finder, argument)
        if position is None:
            raise ImportFailedError(f"{argument!r} is not clickable")
        x, y = position
        for event in ("mousePressed", "mouseReleased"):
            self._send(
                "Input.dispatchMouseEvent", type=event, x=x, y=y, button="left", clickCount=1
            )

    def press_escape(self) -> None:
        for event in ("keyDown", "keyUp"):
            self._send(
                "Input.dispatchKeyEvent",
                type=event,
                key="Escape",
                code="Escape",
                windowsVirtualKeyCode=27,
            )

    def _send(self, method: str, **params: Any) -> dict[str, Any]:
        self._last_id += 1
        self._socket.send(json.dumps({"id": self._last_id, "method": method, "params": params}))
        while True:
            message = json.loads(self._socket.recv())
            if message.get("id") == self._last_id:
                if "error" in message:
                    raise ImportFailedError(f"{method} failed: {message['error']}")
                return message["result"]
