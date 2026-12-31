"""Runs the server as a real process and talks to it with the official SDK client."""

import json
import subprocess
import sys

import pytest
from mcp import Client, StdioServerParameters

PROGRAM = """
import sys, time
from pathlib import Path
sys.path.insert(0, {tests!r})
from unit.conftest import make_service
from unit.fakes import FakeEverdo
from everdo_mcp.server import build_server
everdo = FakeEverdo(Path({db!r}))
everdo.before_build = lambda: time.sleep({import_seconds})
build_server(make_service(everdo), "server").run()
"""


@pytest.fixture
def command(tmp_path, request):
    program = PROGRAM.format(
        tests=str(request.config.rootpath / "tests"),
        db=str(tmp_path / "db"),
        import_seconds=getattr(request, "param", 0),
    )
    return [sys.executable, "-c", program]


@pytest.fixture
def parameters(command):
    return StdioServerParameters(command=command[0], args=command[1:])


def exchange(command, *lines):
    text = "".join(line if isinstance(line, str) else json.dumps(line) + "\n" for line in lines)
    result = subprocess.run(command, input=text, capture_output=True, text=True, timeout=30)
    assert result.returncode == 0, result.stderr
    return [json.loads(line) for line in result.stdout.splitlines()]


def text_of(result):
    return "".join(part.text for part in result.content if part.type == "text")


def request(method, id=1, **params):
    return {"jsonrpc": "2.0", "id": id, "method": method, "params": params}


async def test_official_client_can_list_and_call_tools(parameters):
    async with Client(parameters) as client:
        tools = {tool.name: tool for tool in (await client.list_tools()).tools}
        assert set(tools) == {
            "list_items",
            "get_item",
            "list_tags",
            "sync_status",
            "capture",
            "create_items",
            "update_items",
            "complete_items",
            "trash_items",
        }
        hints = {name: tool.annotations for name, tool in tools.items() if tool.annotations}
        assert hints["list_items"].read_only_hint is True
        assert hints["trash_items"].destructive_hint is True
        assert tools["get_item"].input_schema["required"] == ["id"]
        assert client.instructions and "capture" in client.instructions

        new = {"items": [{"title": "קניות", "list": "next"}]}
        created = await client.call_tool("create_items", new)
        assert not created.is_error, created.content
        listed = await client.call_tool("list_items", {"view": "next"})
        assert listed.structured_content["items"][0]["title"] == "קניות"
        assert json.loads(text_of(listed)) == listed.structured_content


@pytest.mark.parametrize(
    ("tool", "arguments", "message"),
    [
        ("get_item", {"id": "FFFFFFFF"}, "No item with id"),
        ("get_item", {}, "id"),
        ("list_items", {"view": "nonsense"}, "view"),
        ("list_items", {"viewer": "next"}, "viewer"),
        ("create_items", {"items": []}, "items"),
        ("create_items", {"items": [{"title": "x", "colour": "red"}]}, "colour"),
    ],
)
async def test_bad_calls_are_explained_to_the_model(parameters, tool, arguments, message):
    async with Client(parameters) as client:
        result = await client.call_tool(tool, arguments)
        assert result.is_error
        assert message in text_of(result)


def test_version_negotiation(command):
    known, unknown = exchange(
        command,
        request("initialize", 1, protocolVersion="2025-06-18", capabilities={}),
        request("initialize", 2, protocolVersion="1999-01-01", capabilities={}),
    )
    assert known["result"]["protocolVersion"] == "2025-06-18"
    assert unknown["result"]["protocolVersion"] == "2025-11-25"


def test_protocol_errors_do_not_stop_the_server(command):
    replies = exchange(
        command,
        "not json\n",
        "[]\n",
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        request("no/such/method", 2),
        request("tools/call", 3, name="no_such_tool", arguments={}),
        request("ping", 4),
    )
    assert [r["id"] for r in replies] == [None, None, 2, 3, 4]
    assert [r.get("error", {}).get("code") for r in replies] == [
        -32700,
        -32600,
        -32601,
        -32602,
        None,
    ]


@pytest.mark.parametrize("command", [1], indirect=True)
def test_a_slow_write_does_not_block_other_requests(command):
    write = request("tools/call", 1, name="create_items", arguments={"items": [{"title": "x"}]})
    replies = exchange(command, write, request("ping", 2))
    assert [r["id"] for r in replies] == [2, 1]
    assert replies[1]["result"]["isError"] is False


def test_heavy_modules_are_not_loaded_at_startup():
    """Each MCP session is a process, so this memory multiplies. See docs/how-it-works.md."""
    code = "import sys, everdo_mcp.server; print(*sys.modules)"
    loaded = subprocess.run(
        [sys.executable, "-c", code], capture_output=True, text=True, check=True
    )
    assert {"mcp", "ssl", "urllib.request", "websocket"}.isdisjoint(loaded.stdout.split())
