"""Compares MCP server executables next to one real Everdo. Run it with scripts/bench.sh.

Usage: bench.py <name>=<executable>...
"""

import json
import os
import subprocess
import sys
import time
from pathlib import Path
from statistics import median, quantiles

ITEMS = 2000
STARTS = 15
SESSIONS = 4
READS = 500
WRITES = 2
ROUNDS = 2
# The TypeScript server compiles code once in the background after it starts.
SETTLE_SECONDS = 3
IDLE_SECONDS = 3
TICKS = os.sysconf("SC_CLK_TCK")
HELLO = {
    "protocolVersion": "2025-06-18",
    "capabilities": {},
    "clientInfo": {"name": "bench", "version": "1"},
}
READ_MIX = [
    ("list_items", {"view": "next"}),
    ("list_items", {"view": "all", "query": "item 19"}),
    ("list_items", {"view": "all", "limit": 10, "offset": 500}),
    ("list_tags", {}),
]


class Session:
    def __init__(self, executable: str) -> None:
        self.process = subprocess.Popen(
            [executable], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL
        )
        self.last_id = 0
        self.request("initialize", HELLO)
        self.send({"method": "notifications/initialized"})
        self.request("tools/list", {})

    def send(self, message: dict) -> None:
        self.process.stdin.write(json.dumps({"jsonrpc": "2.0", **message}).encode() + b"\n")
        self.process.stdin.flush()

    def request(self, method: str, params: dict) -> dict:
        self.last_id += 1
        self.send({"id": self.last_id, "method": method, "params": params})
        while True:
            reply = json.loads(self.process.stdout.readline())
            if reply.get("id") == self.last_id:
                return reply["result"]

    def call(self, name: str, arguments: dict) -> dict:
        result = self.request("tools/call", {"name": name, "arguments": arguments})
        if result.get("isError"):
            raise RuntimeError(f"{name} failed: {result['content']}")
        return result["structuredContent"]

    def cpu_seconds(self, children: bool = False) -> float:
        stat = Path(f"/proc/{self.process.pid}/stat").read_text().rsplit(")", 1)[1].split()
        return sum(map(int, stat[11 : 15 if children else 13])) / TICKS

    def memory_mb(self) -> dict[str, float]:
        lines = Path(f"/proc/{self.process.pid}/smaps_rollup").read_text().splitlines()[1:]
        kb = {line.split(":")[0]: int(line.split()[1]) for line in lines}
        private = kb["Private_Clean"] + kb["Private_Dirty"]
        return {"private": private / 1024, "resident": kb["Rss"] / 1024}

    def close(self) -> float:
        """Returns the CPU seconds of the whole life of the process."""
        self.process.stdin.close()
        _, status, usage = os.wait4(self.process.pid, 0)
        self.process.returncode = os.waitstatus_to_exitcode(status)
        return usage.ru_utime + usage.ru_stime


def fill(executable: str) -> None:
    session = Session(executable)
    missing = ITEMS - session.call("list_items", {"view": "all", "limit": 1})["total"]
    if missing > 0:
        note = "Some *markdown* text about this item. " * 5
        items = [
            {"title": f"item {n}", "list": "next", "note": note, "tags": [f"tag {n % 10}"]}
            for n in range(missing)
        ]
        session.call("create_items", {"items": items, "create_missing_tags": True})
    session.close()


def measure(executable: str, samples: dict[str, list[float]]) -> None:
    def add(name: str, *values: float) -> None:
        samples.setdefault(name, []).extend(values)

    for _ in range(STARTS):
        started = time.perf_counter()
        session = Session(executable)
        add("start until tools are listed, ms", (time.perf_counter() - started) * 1000)
        add("CPU to start and stop, ms", session.close() * 1000)

    sessions = [Session(executable) for _ in range(SESSIONS)]
    time.sleep(SETTLE_SECONDS)
    session = sessions[0]
    idle = [s.memory_mb() for s in sessions]
    add("private memory, idle, MB", *(m["private"] for m in idle))
    add("resident memory, idle, MB", *(m["resident"] for m in idle))
    cpu = session.cpu_seconds()
    time.sleep(IDLE_SECONDS)
    add("CPU while idle, ms per s", (session.cpu_seconds() - cpu) * 1000 / IDLE_SECONDS)

    cpu, latencies = session.cpu_seconds(), []
    for index in range(READS):
        started = time.perf_counter()
        session.call(*READ_MIX[index % len(READ_MIX)])
        latencies.append((time.perf_counter() - started) * 1000)
    add("CPU per read, ms", (session.cpu_seconds() - cpu) * 1000 / READS)
    add("read latency, median, ms", median(latencies))
    add("read latency, 95th percentile, ms", quantiles(latencies, n=20)[-1])
    after = session.memory_mb()
    add(f"private memory after {READS} reads, MB", after["private"])
    add(f"resident memory after {READS} reads, MB", after["resident"])

    session = sessions[1]
    item = session.call("list_items", {"view": "all", "query": "item 7", "limit": 1})["items"][0]
    own, everything = session.cpu_seconds(), session.cpu_seconds(children=True)
    for index in range(WRITES):
        started = time.perf_counter()
        change = {"id": item["id"], "time_minutes": 1 + time.time_ns() % 100_000 + index}
        session.call("update_items", {"updates": [change]})
        add("write duration, s", time.perf_counter() - started)
    add("CPU per write, ms", (session.cpu_seconds() - own) * 1000 / WRITES)
    total = session.cpu_seconds(children=True) - everything
    add("CPU per write with xdotool, ms", total * 1000 / WRITES)
    add(f"private memory after {WRITES} writes, MB", session.memory_mb()["private"])
    for open_session in sessions:
        open_session.close()


def main() -> None:
    servers = dict(argument.split("=") for argument in sys.argv[1:])
    fill(next(iter(servers.values())))
    results: dict[str, dict[str, list[float]]] = {name: {} for name in servers}
    for round_number in range(ROUNDS):
        # Alternate the order, so that neither always runs on the warmer computer.
        for name in list(servers)[:: -1 if round_number % 2 else 1]:
            measure(servers[name], results[name])
    print(f"{'median (lowest to highest)':40}" + "".join(f"{name:>28}" for name in servers))
    for metric in next(iter(results.values())):
        cells = [results[name][metric] for name in servers]
        texts = [f"{median(c):.2f} ({min(c):.2f} to {max(c):.2f})" for c in cells]
        print(f"{metric:40}" + "".join(f"{text:>28}" for text in texts))


main()
