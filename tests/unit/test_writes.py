import pytest
from unit.conftest import NOW

from everdo_mcp.errors import EverdoError, WriteNotConfirmedError
from everdo_mcp.model import ItemUpdate, NewItem

STAMP = int(NOW.timestamp())


def test_update_changes_only_the_requested_field(everdo, service):
    item = everdo.add_item(
        "A1", "Old", note="keep", time=30, notification_time=123, hide_note=1, energy=2
    )
    before = everdo.row(item)

    service.update([ItemUpdate(id=item, title="New")])

    after = everdo.row(item)
    changed = {k for k in after if after[k] != before[k]}
    assert after["title"] == "New"
    assert changed <= {"title", "title_ts", "changed_ts", "sync_id"}


def test_update_is_visible_to_incremental_sync(everdo, service):
    """Sync skips items whose changed_ts is older than a peer's last sync tick."""
    item = everdo.add_item("A1", "Old", sync_id=None)
    service.update([ItemUpdate(id=item, title="New")])
    row = everdo.row(item)
    assert row["sync_id"] == item
    assert row["title_ts"] == STAMP
    assert STAMP < row["changed_ts"] <= STAMP + 30


def test_update_keeps_an_edit_that_synced_in_just_before_import(everdo, service):
    item = everdo.add_item("A1", "Title", note="old note")
    everdo.before_build = lambda: everdo.add_item("A1", "Title", note="from other computer")
    service.update([ItemUpdate(id=item, time_minutes=5)])
    assert everdo.row(item)["note"] == "from other computer"
    assert everdo.row(item)["time"] == 5


def test_dates_are_local_midnight(everdo, service):
    item = everdo.add_item("A1", "Pay")
    result = service.update([ItemUpdate(id=item, due_date="2027-01-05")])
    assert everdo.row(item)["due_date"] == 1_799_100_000  # measured from the UI in Asia/Jerusalem
    assert result[0]["due_date"] == "2027-01-05"


def test_clear_removes_values(everdo, service):
    item = everdo.add_item("A1", "x", due_date=1_799_100_000, note="n")
    service.update([ItemUpdate(id=item, clear=["due_date", "note"])])
    row = everdo.row(item)
    assert (row["due_date"], row["note"]) == (None, None)


def test_setting_a_start_date_schedules_the_item(everdo, service):
    item = everdo.add_item("A1", "x")
    service.update([ItemUpdate(id=item, start_date="2027-01-05")])
    assert everdo.row(item)["list"] == "s"


def test_scheduled_without_a_date_is_rejected(everdo, service):
    item = everdo.add_item("A1", "x")
    with pytest.raises(EverdoError, match="start_date"):
        service.update([ItemUpdate(id=item, list="scheduled")])
    assert everdo.imports == []


def test_create_project_with_children_and_new_tag(everdo, service):
    everdo.add_tag("BB", "Work", "a")
    project = service.create([NewItem(title="Trip", type="project")])[0]
    child = service.create(
        [NewItem(title="Pack", list="next", parent_id=project["id"], tags=["work", "travel"])],
        create_missing_tags=True,
    )[0]
    assert project["list"] == "active"
    assert child["parent"] == {"id": project["id"], "title": "Trip"}
    assert sorted(child["tags"]) == ["Work", "travel"]


def test_new_projects_are_sequential_like_in_the_ui(everdo, service):
    created = service.create(
        [NewItem(title="A", type="project"), NewItem(title="B", type="project", sequential=False)]
    )
    assert [everdo.row(p["id"])["num_parallel_actions"] for p in created] == [1, None]
    service.update([ItemUpdate(id=created[0]["id"], sequential=False)])
    assert everdo.row(created[0]["id"])["num_parallel_actions"] is None


def test_batch_order_is_kept_in_sequential_projects(everdo, service):
    """Everdo orders siblings by creation time, so a batch must not share one timestamp."""
    project = everdo.add_item("F1", "P", type="p", num_parallel_actions=1)
    steps = [NewItem(title=f"step {n}", list="next", parent_id=project) for n in range(6)]
    created = service.create(steps)
    times = [everdo.row(item["id"])["created_on"] for item in created]
    assert times == sorted(set(times)) and times[-1] == STAMP
    assert service.list_items("next")["items"][0]["title"] == "step 0"


def test_dropped_project_mentions_the_free_version_limit(everdo, service):
    everdo.ignore_imports = True
    with pytest.raises(WriteNotConfirmedError, match="5 projects"):
        service.create([NewItem(title="P", type="project")])


def test_only_projects_can_be_sequential(everdo, service):
    with pytest.raises(EverdoError, match="project"):
        service.create([NewItem(title="x", sequential=True)])


def test_unknown_tag_is_an_error_by_default(everdo, service):
    with pytest.raises(EverdoError, match="travle"):
        service.create([NewItem(title="x", tags=["travle"])])
    assert everdo.imports == []


def test_waiting_for_creates_a_contact(everdo, service):
    item = service.create([NewItem(title="Reply", waiting_for="Bob")], create_missing_tags=True)[0]
    assert (item["list"], item["waiting_for"]) == ("waiting", "Bob")


def test_parent_must_be_a_project_for_actions(everdo, service):
    other = everdo.add_item("A1", "just an action")
    with pytest.raises(EverdoError, match="project"):
        service.create([NewItem(title="x", parent_id=other)])


def test_projects_cannot_live_in_the_inbox(service):
    with pytest.raises(EverdoError, match="inbox"):
        service.create([NewItem(title="x", type="project", list="inbox")])


def test_complete_and_reopen(everdo, service):
    item = everdo.add_item("A1", "x", list="i")
    service.set_completed([item], True)
    assert everdo.row(item)["completed_on"] == STAMP
    assert everdo.row(item)["list"] == "i"  # the UI leaves the list alone too
    service.set_completed([item], False)
    assert everdo.row(item)["completed_on"] is None


def test_reopening_an_archived_item_makes_it_active(everdo, service):
    item = everdo.add_item("A1", "x", list="r", completed_on=5)
    service.set_completed([item], False)
    assert everdo.row(item)["list"] == "a"


def test_repeating_templates_cannot_be_completed(everdo, service):
    item = everdo.add_item("A1", "x", list="s", schedule={"type": "Daily", "period": 1})
    with pytest.raises(EverdoError, match="repeating"):
        service.set_completed([item], True)


def test_repeat_schedule_survives_an_edit(everdo, service):
    item = everdo.add_item("A1", "x", list="s", schedule={"type": "Daily", "period": 1})
    before = everdo.row(item)["schedule"]
    service.update([ItemUpdate(id=item, title="y")])
    assert everdo.row(item)["schedule"] == before


def test_trash(everdo, service):
    item = everdo.add_item("A1", "x")
    assert service.trash([item])[0]["list"] == "trash"


def test_batch_is_a_single_import(everdo, service):
    ids = [everdo.add_item(f"A{n}", str(n)) for n in range(5)]
    service.set_completed(ids, True)
    assert len(everdo.imports) == 1


def test_unique_id_prefix_is_accepted_and_ambiguous_is_not(everdo, service):
    everdo.add_item("ABCD1111", "one")
    everdo.add_item("ABCD1112", "two")
    service.update([ItemUpdate(id="abcd1111", title="1")])
    with pytest.raises(EverdoError, match="ambiguous"):
        service.update([ItemUpdate(id="ABCD111", title="x")])
    with pytest.raises(EverdoError, match="No item"):
        service.update([ItemUpdate(id="FFFFFFFF", title="x")])


def test_silent_import_failure_is_reported(everdo, service):
    item = everdo.add_item("A1", "x")
    everdo.ignore_imports = True
    with pytest.raises(WriteNotConfirmedError):
        service.update([ItemUpdate(id=item, title="y")])


def test_empty_update_is_rejected(everdo, service):
    item = everdo.add_item("A1", "x")
    with pytest.raises(EverdoError, match="nothing to change"):
        service.update([ItemUpdate(id=item)])


def test_capture_uses_the_official_api(everdo, service):
    item = service.capture("Milk", None, focused=True)
    assert (item["title"], item["list"], item["focused"]) == ("Milk", "inbox", True)
    assert everdo.imports == []
