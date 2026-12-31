"""Two real Everdo instances: the companion (sync server) and a desktop (sync client).

Run with scripts/e2e.sh (needs Docker and an installed Everdo app).
"""

import json
import os
import subprocess
import time

from mcp import Client, StdioServerParameters

IMAGE = os.environ.get("EVERDO_MCP_IMAGE", "everdo-mcp")
APP_DIR = os.environ.get("EVERDO_APP_DIR", "/snap/everdo/current")
SYNC_DEADLINE_SECONDS = 25
TIMEZONE = "Asia/Jerusalem"

QUERY = """
import json, sqlite3, sys
db = sqlite3.connect("file:/data/db?mode=ro", uri=True, timeout=5)
db.row_factory = sqlite3.Row
rows = db.execute(sys.argv[1], sys.argv[2:]).fetchall()
print(json.dumps([{k: v.hex() if isinstance(v, bytes) else v for k, v in dict(r).items()}
                  for r in rows]))
"""
VISIBLE_TEXT = """
from pathlib import Path
from everdo_mcp.importer import HeadlessImporter
importer = HeadlessImporter("http://127.0.0.1:9222", ":9", Path("/tmp/unused"))
with importer._page() as page:
    print(page.find("(() => document.body.innerText)", ""))
"""
DISMISS_FIRST_RUN_OFFERS = """
from pathlib import Path
from everdo_mcp.importer import HeadlessImporter
importer = HeadlessImporter("http://127.0.0.1:9222", ":9", Path("/tmp/unused"))
with importer._page() as page:
    importer._reach_main_window(page)
"""


def docker(*arguments, check=True):
    result = subprocess.run(["docker", *arguments], capture_output=True, text=True)
    if check and result.returncode != 0:
        raise AssertionError(f"docker {arguments[0]} failed: {result.stderr}")
    # Everdo logs to stderr, which `docker logs` passes through as such.
    return (result.stdout + (result.stderr if arguments[0] == "logs" else "")).strip()


class Computer:
    def __init__(self, name, network, **env):
        self.name = name
        env = {"TZ": TIMEZONE, "EVERDO_API_KEY": "e2ekey", **env}
        variables = [part for key, value in env.items() for part in ("-e", f"{key}={value}")]
        docker(
            *("run", "--detach", "--init", "--shm-size=512m", "--name", name),
            *("--network", network, "--health-interval=2s", *variables),
            *("--volume", f"{APP_DIR}:/opt/everdo:ro", "--volume", "/data", IMAGE),
        )

    def wait_healthy(self):
        for _ in range(60):
            status = docker("inspect", "--format", "{{.State.Health.Status}}", self.name)
            if status == "healthy":
                return
            time.sleep(1)
        raise AssertionError(docker("logs", self.name))

    def python(self, code, *arguments):
        return docker("exec", self.name, "python", "-c", code, *arguments)

    def sql(self, query, *arguments):
        return json.loads(self.python(QUERY, query, *arguments))

    def item(self, title):
        rows = self.sql("SELECT * FROM item WHERE title = ?", title)
        return rows[0] if rows else None

    def keys(self, *keys):
        for key in keys:
            docker("exec", self.name, "xdotool", "key", key)
            time.sleep(0.6)

    def type_inbox_item(self, title):
        self.keys("Escape", "i")
        docker("exec", self.name, "xdotool", "type", "--delay", "15", title)
        self.keys("Return")

    async def mcp(self, tool, **arguments):
        parameters = StdioServerParameters(
            command="docker", args=["exec", "-i", self.name, "everdo-mcp"]
        )
        async with Client(parameters) as client:
            result = await client.call_tool(tool, arguments)
        assert not result.is_error, result.content
        structured = result.structured_content
        return structured.get("result", structured)


def eventually(condition, description):
    started = time.monotonic()
    while time.monotonic() - started < SYNC_DEADLINE_SECONDS:
        value = condition()
        if value:
            print(f"{description}: {time.monotonic() - started:.1f}s")
            return value
        time.sleep(0.5)
    raise AssertionError(f"Not synced within {SYNC_DEADLINE_SECONDS}s: {description}")
