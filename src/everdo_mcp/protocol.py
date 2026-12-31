"""A tools-only MCP server over stdio.

Every MCP session is its own process, and the official SDK's type definitions alone cost it about
46 MB and a second of startup. This server only offers tools, which needs very little of the
protocol. The tests run it against the official client.

Spec: https://modelcontextprotocol.io/specification/2025-11-25
"""

import json
import logging
import sys
import threading
import time
from collections.abc import Callable
from typing import Any, TextIO, cast

from pydantic import TypeAdapter, ValidationError
from pydantic_core import ArgsKwargs

logger = logging.getLogger(__name__)

# Newest first. They do not differ in the parts used here.
PROTOCOL_VERSIONS = ("2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05")
PARSE_ERROR, INVALID_REQUEST, METHOD_NOT_FOUND, INVALID_PARAMS, INTERNAL_ERROR = (
    -32700,
    -32600,
    -32601,
    -32602,
    -32603,
)


class ToolError(Exception):
    """An anticipated failure whose message is shown to the model."""


class _ProtocolError(Exception):
    def __init__(self, code: int, message: str) -> None:
        super().__init__(message)
        self.code = code


class _Tool:
    def __init__(self, function: Callable[..., Any], annotations: dict[str, bool]) -> None:
        self._adapter: TypeAdapter[Any] = TypeAdapter(cast(Any, function))
        self.definition = {
            "name": function.__name__,
            "description": function.__doc__,
            "inputSchema": self._adapter.json_schema(),
            "annotations": annotations,
        }

    def call(self, arguments: dict[str, Any]) -> Any:
        try:
            return self._adapter.validate_python(ArgsKwargs((), arguments))
        except ValidationError as error:
            problems = (
                f"{'.'.join(map(str, problem['loc']))}: {problem['msg']}"
                for problem in error.errors(include_url=False)
            )
            raise ToolError(f"Invalid arguments: {'; '.join(problems)}") from error


class StdioServer:
    def __init__(self, name: str, version: str, instructions: str) -> None:
        self._info = {"name": name, "version": version}
        self._instructions = instructions
        self._tools: dict[str, _Tool] = {}
        self._output_lock = threading.Lock()

    def tool(self, annotations: dict[str, bool]) -> Callable[[Callable[..., Any]], None]:
        """Register a function as a tool, described by its name, docstring and type hints."""

        def register(function: Callable[..., Any]) -> None:
            self._tools[function.__name__] = _Tool(function, annotations)

        return register

    def run(self, source: TextIO | None = None) -> None:
        """Serve until the client closes the stream, then finish the calls in progress."""
        calls: list[threading.Thread] = []
        for line in source or sys.stdin:
            if not line.strip():
                continue
            try:
                message = json.loads(line)
            except ValueError:
                self._fail(None, PARSE_ERROR, "Invalid JSON")
                continue
            if not isinstance(message, dict):
                self._fail(None, INVALID_REQUEST, "Expected a JSON object")
            elif "id" in message and "method" in message:
                if message["method"] == "tools/call":
                    # Writes take seconds; pings and reads must not wait for them.
                    calls = [call for call in calls if call.is_alive()]
                    calls.append(threading.Thread(target=self._answer, args=(message,)))
                    calls[-1].start()
                else:
                    self._answer(message)
            # Anything else is a notification, and none of them need a reaction.
        for call in calls:
            call.join()

    def _answer(self, message: dict[str, Any]) -> None:
        try:
            result = self._handle(message["method"], message.get("params") or {})
        except _ProtocolError as error:
            self._fail(message["id"], error.code, str(error))
        except Exception:
            logger.exception("%s failed", message["method"])
            self._fail(message["id"], INTERNAL_ERROR, "Internal error; see the server's log")
        else:
            self._send({"id": message["id"], "result": result})

    def _handle(self, method: str, params: dict[str, Any]) -> dict[str, Any]:
        match method:
            case "initialize":
                requested = params.get("protocolVersion")
                known = requested in PROTOCOL_VERSIONS
                return {
                    "protocolVersion": requested if known else PROTOCOL_VERSIONS[0],
                    "capabilities": {"tools": {}},
                    "serverInfo": self._info,
                    "instructions": self._instructions,
                }
            case "ping":
                return {}
            case "tools/list":
                return {"tools": [tool.definition for tool in self._tools.values()]}
            case "tools/call":
                return self._call(params)
        raise _ProtocolError(METHOD_NOT_FOUND, f"Unknown method {method!r}")

    def _call(self, params: dict[str, Any]) -> dict[str, Any]:
        name = params.get("name")
        tool = self._tools.get(name) if isinstance(name, str) else None
        if tool is None:
            raise _ProtocolError(INVALID_PARAMS, f"Unknown tool {name!r}")
        started = time.monotonic()
        try:
            value = tool.call(params.get("arguments") or {})
        except ToolError as error:
            return _content(str(error), is_error=True)
        except Exception as error:
            logger.exception("%s failed", name)
            return _content(f"{name} failed unexpectedly: {error!r}", is_error=True)
        logger.debug("%s took %.2fs", name, time.monotonic() - started)
        # The spec requires structuredContent to be an object, so lists are wrapped.
        structured = value if isinstance(value, dict) else {"result": value}
        return {
            **_content(json.dumps(structured, ensure_ascii=False), is_error=False),
            "structuredContent": structured,
        }

    def _fail(self, request_id: Any, code: int, message: str) -> None:
        self._send({"id": request_id, "error": {"code": code, "message": message}})

    def _send(self, message: dict[str, Any]) -> None:
        # ASCII escapes keep this independent of the container's locale.
        line = json.dumps({"jsonrpc": "2.0", **message})
        with self._output_lock:
            sys.stdout.write(line + "\n")
            sys.stdout.flush()


def _content(text: str, is_error: bool) -> dict[str, Any]:
    return {"content": [{"type": "text", "text": text}], "isError": is_error}
