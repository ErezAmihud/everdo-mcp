"""Changes that start elsewhere: the UI, a sync client, parallel sessions, a late computer."""

import asyncio

import pytest
from e2e.harness import docker, eventually

pytestmark = pytest.mark.e2e


async def test_ui_changes_reach_the_mcp(computers):
    companion, desktop = computers
    desktop.type_inbox_item("typed on desktop")
    eventually(lambda: companion.item("typed on desktop"), "UI create")
    listed = await companion.mcp("list_items", view="inbox", query="typed on desktop")
    assert listed["total"] == 1


async def test_mcp_also_works_on_a_sync_client(computers):
    companion, desktop = computers
    item = await desktop.mcp("capture", title="from client")
    eventually(lambda: companion.item("from client"), "client capture")
    await desktop.mcp("update_items", updates=[{"id": item["id"], "title": "client edit"}])
    eventually(lambda: companion.item("client edit"), "client update")


async def test_parallel_mcp_clients_do_not_collide(computers):
    companion, _ = computers
    titles = [f"parallel {n}" for n in range(3)]
    await asyncio.gather(
        *(companion.mcp("create_items", items=[{"title": title}]) for title in titles)
    )
    assert all(companion.item(title) for title in titles)


async def test_computer_that_was_off_catches_up(computers):
    companion, desktop = computers
    item = await companion.mcp("capture", title="before shutdown")
    eventually(lambda: desktop.item("before shutdown"), "before shutdown")
    docker("stop", desktop.name)
    await companion.mcp("update_items", updates=[{"id": item["id"], "title": "while off"}])
    # Outlive the changed_ts margin, so catching up cannot depend on it.
    await asyncio.sleep(20)
    docker("start", desktop.name)
    desktop.wait_healthy()
    eventually(lambda: desktop.item("while off"), "catch up after restart")
