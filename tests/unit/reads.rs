use std::sync::Arc;

use everdo_mcp::database::EverdoDatabase;
use serde_json::{Value, json};

use crate::fake_everdo::{FakeEverdo, NOW, assert_fails, assert_includes};

fn list(everdo: &Arc<FakeEverdo>, query: Value) -> anyhow::Result<Value> {
    everdo.service().list_items(&serde_json::from_value(query)?)
}

fn titles(everdo: &Arc<FakeEverdo>, query: Value) -> Vec<String> {
    let listed = list(everdo, query).unwrap();
    let items = listed["items"].as_array().unwrap();
    items.iter().map(|item| item["title"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn next_hides_actions_whose_project_is_not_active() {
    let everdo = FakeEverdo::new();
    let active = everdo.add_item("F1", "Active", json!({ "type": "p" }));
    let someday = everdo.add_item("F2", "Later", json!({ "type": "p", "list": "m" }));
    let done = everdo.add_item("F3", "Done", json!({ "type": "p", "completed_on": 5 }));
    everdo.add_item("A1", "do me", json!({ "parent_id": active }));
    everdo.add_item("A2", "later", json!({ "parent_id": someday }));
    everdo.add_item("A3", "finished", json!({ "parent_id": done }));
    everdo.add_item("A4", "standalone", json!({}));
    everdo.add_item("A5", "completed", json!({ "completed_on": 9 }));
    assert_eq!(titles(&everdo, json!({})), ["do me", "standalone"]);
}

#[test]
fn next_honours_sequential_projects() {
    let everdo = FakeEverdo::new();
    let project = everdo.add_item("F1", "Seq", json!({ "type": "p", "num_parallel_actions": 1 }));
    everdo.add_item("A1", "second", json!({ "parent_id": project, "position_child": 20 }));
    everdo.add_item("A2", "first", json!({ "parent_id": project, "position_child": 10 }));
    assert_eq!(titles(&everdo, json!({ "view": "next" })), ["first"]);
    assert_eq!(titles(&everdo, json!({ "view": "all", "project": "Seq" })), ["first", "second"]);
}

#[test]
fn each_view_shows_its_own_items() {
    let everdo = FakeEverdo::new();
    for (index, code) in ["i", "w", "m", "s", "d"].iter().enumerate() {
        everdo.add_item(&format!("A{index}"), code, json!({ "list": code }));
    }
    everdo.add_item("B1", "p", json!({ "type": "p" }));
    everdo.add_item("B2", "l", json!({ "type": "l" }));
    everdo.add_item("B3", "c", json!({ "completed_on": 5 }));
    everdo.add_item("B4", "f", json!({ "is_focused": 1 }));
    for (view, expected) in [
        ("inbox", "i"),
        ("waiting", "w"),
        ("someday", "m"),
        ("scheduled", "s"),
        ("projects", "p"),
        ("notebooks", "l"),
        ("trash", "d"),
        ("done", "c"),
        ("focus", "f"),
    ] {
        assert_eq!(titles(&everdo, json!({ "view": view })), [expected], "{view}");
    }
}

#[test]
fn filters_and_paging() {
    let everdo = FakeEverdo::new();
    let tag = everdo.add_tag("BB", "Work", "a");
    for n in 0..5 {
        let tags = if n < 4 { json!([tag]) } else { json!([]) };
        let fields = json!({ "tags": tags, "note": "100% sure" });
        everdo.add_item(&format!("A{n}"), &format!("task {n}"), fields);
    }
    let query = json!({ "view": "all", "tag": "work", "query": "100%", "limit": 3, "offset": 2 });
    assert_eq!(titles(&everdo, query.clone()), ["task 2", "task 3"]);
    assert_eq!(list(&everdo, query).unwrap()["total"], 4);
}

#[test]
fn query_wildcards_are_literal() {
    let everdo = FakeEverdo::new();
    everdo.add_item("A1", "plain", json!({}));
    assert!(titles(&everdo, json!({ "view": "all", "query": "%" })).is_empty());
}

#[test]
fn unknown_project_and_tag_are_errors() {
    let everdo = FakeEverdo::new();
    assert_fails(list(&everdo, json!({ "project": "nope" })), "project");
    assert_fails(list(&everdo, json!({ "tag": "nope" })), "tag");
}

#[test]
fn long_notes_are_truncated_in_lists_only() {
    let everdo = FakeEverdo::new();
    // Cutting by bytes would split these characters.
    let note = "ש🎉".repeat(500);
    let id = everdo.add_item("A1", "x", json!({ "note": note }));
    let listed = list(&everdo, json!({ "view": "all" })).unwrap();
    let preview = json!([{ "note_truncated": true, "note": "ש🎉".repeat(140) }]);
    assert_includes(listed["items"].clone(), preview);
    assert_eq!(everdo.service().get(&id).unwrap()["note"], note);
}

#[test]
fn a_project_includes_its_children() {
    let everdo = FakeEverdo::new();
    let project = everdo.add_item("F1", "P", json!({ "type": "p" }));
    everdo.add_item("A1", "child", json!({ "parent_id": project }));
    let found = everdo.service().get(&project).unwrap();
    assert_includes(found, json!({ "children": [{ "title": "child" }] }));
}

#[test]
fn empty_fields_are_left_out() {
    let everdo = FakeEverdo::new();
    let id = everdo.add_item("A1", "x", json!({ "completed_on": NOW }));
    let expected = json!({
        "id": id,
        "title": "x",
        "type": "action",
        "list": "next",
        "completed_on": "2026-12-31T12:00:00+02:00",
    });
    assert_eq!(Value::Object(everdo.service().get(&id).unwrap()), expected);
}

#[test]
fn a_missing_database_is_explained() {
    assert_fails(EverdoDatabase::new("/nonexistent/db").tags(), "Is Everdo running?");
}
