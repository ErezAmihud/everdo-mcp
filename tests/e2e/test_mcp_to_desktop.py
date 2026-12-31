"""MCP writes arrive on another computer, and the two agree on the result."""

import pytest
from e2e.harness import VISIBLE_TEXT, eventually

pytestmark = pytest.mark.e2e


async def test_mcp_changes_reach_the_other_computer(computers):
    companion, desktop = computers

    await companion.mcp("capture", title="captured", note="n")
    eventually(lambda: desktop.item("captured"), "capture")

    project = (await companion.mcp("create_items", items=[{"title": "Trip", "type": "project"}]))[0]
    action = (
        await companion.mcp(
            "create_items",
            items=[
                {
                    "title": "Pack bags",
                    "list": "next",
                    "parent_id": project["id"],
                    "tags": ["travel"],
                    "due_date": "2027-01-05",
                }
            ],
            create_missing_tags=True,
        )
    )[0]
    synced = eventually(lambda: desktop.item("Pack bags"), "create")
    assert synced["parent_id"].upper() == project["id"]
    assert synced["due_date"] == 1_799_100_000
    tags = "SELECT t.title FROM tagitem ti JOIN tag t ON t.id = ti.tag_id WHERE hex(item_id) = ?"
    assert desktop.sql(tags, action["id"]) == [{"title": "travel"}]

    await companion.mcp("update_items", updates=[{"id": action["id"], "title": "Pack light"}])
    eventually(lambda: desktop.item("Pack light"), "update")
    await companion.mcp("complete_items", ids=[action["id"]])
    eventually(lambda: desktop.item("Pack light")["completed_on"], "complete")
    await companion.mcp("trash_items", ids=[action["id"]])
    eventually(lambda: desktop.item("Pack light")["list"] == "d", "trash")


async def test_next_view_matches_the_ui(computers):
    companion, desktop = computers
    await companion.mcp(
        "create_items",
        items=[{"title": "Sequential", "type": "project"}, {"title": "Someday", "type": "project"}],
    )
    projects = {title: companion.item(title)["id"] for title in ("Sequential", "Someday")}
    await companion.mcp(
        "create_items",
        items=[
            {"title": f"{parent} step {n}", "list": "next", "parent_id": projects[parent]}
            for parent in projects
            for n in (1, 2)
        ],
    )
    await companion.mcp("update_items", updates=[{"id": projects["Someday"], "list": "someday"}])
    eventually(lambda: desktop.item("Someday")["list"] == "m", "someday project")

    listed = await companion.mcp("list_items", view="next", limit=500)
    desktop.keys("Escape", "2")
    lines = {" ".join(line.split()) for line in desktop.python(VISIBLE_TEXT).splitlines()}
    actions = desktop.sql(
        """SELECT i.title, p.title AS project FROM item i LEFT JOIN item p ON p.id = i.parent_id
           WHERE i.type = 'a'"""
    )
    # A row reads "title project" for actions that belong to a project.
    shown = {a["title"] for a in actions if f"{a['title']} {a['project'] or ''}".strip() in lines}
    titles = {item["title"] for item in listed["items"]}
    assert titles == shown
    assert "Sequential step 1" in titles and "Sequential step 2" not in titles
