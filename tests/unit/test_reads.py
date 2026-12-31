import pytest

from everdo_mcp.errors import EverdoError


def titles(result):
    return [item["title"] for item in result["items"]]


def test_next_hides_actions_whose_project_is_not_active(everdo, service):
    active = everdo.add_item("F1", "Active", type="p")
    someday = everdo.add_item("F2", "Later", type="p", list="m")
    done = everdo.add_item("F3", "Done", type="p", completed_on=5)
    everdo.add_item("A1", "do me", parent_id=active)
    everdo.add_item("A2", "later", parent_id=someday)
    everdo.add_item("A3", "finished", parent_id=done)
    everdo.add_item("A4", "standalone")
    everdo.add_item("A5", "completed", completed_on=9)
    assert sorted(titles(service.list_items("next"))) == ["do me", "standalone"]


def test_next_honours_sequential_projects(everdo, service):
    project = everdo.add_item("F1", "Seq", type="p", num_parallel_actions=1)
    everdo.add_item("A1", "second", parent_id=project, position_child=20)
    everdo.add_item("A2", "first", parent_id=project, position_child=10)
    assert titles(service.list_items("next")) == ["first"]
    assert titles(service.list_items("all", project="Seq")) == ["first", "second"]


@pytest.mark.parametrize(
    ("view", "expected"),
    [
        ("inbox", ["i"]),
        ("waiting", ["w"]),
        ("someday", ["m"]),
        ("scheduled", ["s"]),
        ("projects", ["p"]),
        ("notebooks", ["l"]),
        ("trash", ["d"]),
        ("done", ["c"]),
        ("focus", ["f"]),
    ],
)
def test_views(everdo, service, view, expected):
    for n, code in enumerate("iwmsd"):
        everdo.add_item(f"A{n}", code, list=code)
    everdo.add_item("B1", "p", type="p")
    everdo.add_item("B2", "l", type="l")
    everdo.add_item("B3", "c", completed_on=5)
    everdo.add_item("B4", "f", is_focused=1)
    assert titles(service.list_items(view)) == expected


def test_filters_and_paging(everdo, service):
    tag = everdo.add_tag("BB", "Work", "a")
    for n in range(5):
        everdo.add_item(f"A{n}", f"task {n}", tags=[tag] if n < 4 else [], note="100% sure")
    result = service.list_items("all", tag="work", query="100%", limit=3)
    assert (len(result["items"]), result["total"]) == (3, 4)


def test_query_wildcards_are_literal(everdo, service):
    everdo.add_item("A1", "plain")
    assert service.list_items("all", query="%")["total"] == 0


def test_unknown_project_and_tag_are_errors(service):
    with pytest.raises(EverdoError, match="project"):
        service.list_items("all", project="nope")
    with pytest.raises(EverdoError, match="tag"):
        service.list_items("all", tag="nope")


def test_long_notes_are_truncated_in_lists_only(everdo, service):
    item = everdo.add_item("A1", "x", note="n" * 1000)
    listed = service.list_items("all")["items"][0]
    assert listed["note_truncated"] is True and len(listed["note"]) < 1000
    assert len(service.get(item)["note"]) == 1000


def test_get_project_includes_children(everdo, service):
    project = everdo.add_item("F1", "P", type="p")
    everdo.add_item("A1", "child", parent_id=project)
    assert [c["title"] for c in service.get(project)["children"]] == ["child"]
