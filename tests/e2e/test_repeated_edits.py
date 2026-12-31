"""No edit gets lost, however it lines up with the sync ticks."""

import json

import pytest
from e2e.harness import eventually

pytestmark = pytest.mark.e2e


async def test_repeated_edits_are_never_lost(computers):
    """Guards the changed_ts margin: without it, some imports missed a client's sync tick."""
    companion, desktop = computers
    item = await companion.mcp("capture", title="edit 0")
    for n in range(1, 9):
        await companion.mcp("update_items", updates=[{"id": item["id"], "title": f"edit {n}"}])
        eventually(lambda n=n: desktop.item(f"edit {n}"), f"edit {n}")


async def test_edit_leaves_all_other_columns_alone(computers):
    companion, _ = computers
    title = "This is a repeating action"
    before = companion.item(title)
    await companion.mcp("update_items", updates=[{"id": before["id"], "energy": "high"}])
    after = companion.item(title)
    schedules = [json.loads(row.pop("schedule")) for row in (before, after)]
    assert schedules[0] == schedules[1]
    changed = {key for key in after if after[key] != before[key]}
    assert changed <= {"energy", "energy_ts", "changed_ts", "sync_id"}
