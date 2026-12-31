use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::{scope, sleep};
use std::time::Duration;

use anyhow::Result;
use everdo_mcp::changes::Fields;
use serde_json::{Value, json};

use crate::fake_everdo::{FakeEverdo, NOW, assert_fails, assert_includes};

fn create(everdo: &Arc<FakeEverdo>, items: Value) -> Result<Vec<Fields>> {
    everdo.service().create(&serde_json::from_value::<Vec<_>>(items)?, false)
}

fn create_with_tags(everdo: &Arc<FakeEverdo>, items: Value) -> Result<Vec<Fields>> {
    everdo.service().create(&serde_json::from_value::<Vec<_>>(items)?, true)
}

fn update(everdo: &Arc<FakeEverdo>, change: Value) -> Result<Vec<Fields>> {
    everdo.service().update(&[serde_json::from_value(change)?], false)
}

fn id_of(item: &Fields) -> &str {
    item["id"].as_str().unwrap()
}

#[test]
fn an_update_changes_only_the_requested_field() {
    let everdo = FakeEverdo::new();
    let fields = json!({ "note": "keep", "time": 30, "notification_time": 123, "hide_note": 1, "energy": 2 });
    let id = everdo.add_item("A1", "Old", fields);
    let before = everdo.row(&id);
    update(&everdo, json!({ "id": id, "title": "New" })).unwrap();
    let after = everdo.row(&id);
    assert_eq!(after["title"], "New");
    let is_changed = |column: &&String| after[*column] != before[*column];
    let mut changed: Vec<&String> = after.keys().filter(is_changed).collect();
    changed.sort();
    assert_eq!(changed, ["changed_ts", "sync_id", "title", "title_ts"]);
}

#[test]
fn an_update_is_visible_to_incremental_sync() {
    // Sync skips items whose changed_ts is older than a peer's last sync tick.
    let everdo = FakeEverdo::new();
    let id = everdo.add_item("A1", "Old", json!({ "sync_id": null }));
    update(&everdo, json!({ "id": id, "title": "New" })).unwrap();
    let row = everdo.row(&id);
    let changed_ts = row["changed_ts"].as_i64().unwrap();
    assert!(changed_ts > NOW && changed_ts <= NOW + 30);
    assert_includes(row, json!({ "sync_id": id, "title_ts": NOW }));
}

#[test]
fn an_edit_that_synced_in_just_before_the_import_is_kept() {
    let everdo = FakeEverdo::new();
    let id = everdo.add_item("A1", "Title", json!({ "note": "old note" }));
    everdo.before_build(|everdo| {
        everdo.add_item("A1", "Title", json!({ "note": "from other computer" }));
    });
    update(&everdo, json!({ "id": id, "time_minutes": 5 })).unwrap();
    assert_includes(everdo.row(&id), json!({ "note": "from other computer", "time": 5 }));
}

#[test]
fn dates_are_local_midnight() {
    let everdo = FakeEverdo::new();
    let id = everdo.add_item("A1", "Pay", json!({}));
    let updated = update(&everdo, json!({ "id": id, "due_date": "2027-01-05" })).unwrap();
    // Measured from the UI in Asia/Jerusalem.
    assert_eq!(everdo.row(&id)["due_date"], 1_799_100_000);
    assert_eq!(updated[0]["due_date"], "2027-01-05");
}

#[test]
fn invalid_dates_are_rejected() {
    let everdo = FakeEverdo::new();
    let id = everdo.add_item("A1", "x", json!({}));
    for date in ["2027-02-30", "05/01/2027", "2027-1-5", "tomorrow"] {
        assert_fails(update(&everdo, json!({ "id": id, "due_date": date })), "YYYY-MM-DD");
    }
}

#[test]
fn clear_removes_values() {
    let everdo = FakeEverdo::new();
    let tag = everdo.add_tag("BB", "Work", "l");
    let fields = json!({ "due_date": 1_799_100_000, "note": "n", "tags": [tag] });
    let id = everdo.add_item("A1", "x", fields);
    update(&everdo, json!({ "id": id, "clear": ["due_date", "note", "tags"] })).unwrap();
    assert_includes(everdo.row(&id), json!({ "due_date": null, "note": null, "tags": [] }));
}

#[test]
fn null_means_unchanged() {
    let everdo = FakeEverdo::new();
    let id = everdo.add_item("A1", "x", json!({ "note": "n" }));
    update(&everdo, json!({ "id": id, "title": "y", "note": null })).unwrap();
    assert_includes(everdo.row(&id), json!({ "title": "y", "note": "n" }));
}

#[test]
fn setting_a_start_date_schedules_the_item() {
    let everdo = FakeEverdo::new();
    let id = everdo.add_item("A1", "x", json!({}));
    update(&everdo, json!({ "id": id, "start_date": "2027-01-05" })).unwrap();
    assert_eq!(everdo.row(&id)["list"], "s");
}

#[test]
fn scheduled_without_a_date_is_rejected() {
    let everdo = FakeEverdo::new();
    let id = everdo.add_item("A1", "x", json!({}));
    assert_fails(update(&everdo, json!({ "id": id, "list": "scheduled" })), "start_date");
    assert_eq!(everdo.import_count(), 0);
}

#[test]
fn create_a_project_with_children_and_a_new_tag() {
    let everdo = FakeEverdo::new();
    everdo.add_tag("BB", "Work", "a");
    let project = create(&everdo, json!([{ "title": "Trip", "type": "project" }])).unwrap();
    assert_eq!(project[0]["list"], "active");
    let id = id_of(&project[0]);
    let pack = json!([
        { "title": "Pack", "list": "next", "parent_id": id, "tags": ["work", "travel"] }
    ]);
    let child = create_with_tags(&everdo, pack).unwrap().remove(0);
    let parent = json!({ "id": id, "title": "Trip" });
    assert_includes(child, json!({ "parent": parent, "tags": ["Work", "travel"] }));
}

#[test]
fn new_projects_are_sequential_like_in_the_ui() {
    let everdo = FakeEverdo::new();
    let projects = json!([
        { "title": "A", "type": "project" },
        { "title": "B", "type": "project", "sequential": false },
    ]);
    let created = create(&everdo, projects).unwrap();
    let limits = || -> Vec<Value> {
        let row = |item| everdo.row(id_of(item))["num_parallel_actions"].clone();
        created.iter().map(row).collect()
    };
    assert_eq!(limits(), [json!(1), json!(null)]);
    update(&everdo, json!({ "id": id_of(&created[0]), "sequential": false })).unwrap();
    assert_eq!(limits(), [json!(null), json!(null)]);
}

#[test]
fn batch_order_is_kept_in_sequential_projects() {
    // Everdo orders siblings by creation time, so a batch must not share one timestamp.
    let everdo = FakeEverdo::new();
    let project = everdo.add_item("F1", "P", json!({ "type": "p", "num_parallel_actions": 1 }));
    let step = |n| json!({ "title": format!("step {n}"), "list": "next", "parent_id": project });
    let created = create(&everdo, json!([step(0), step(1), step(2)])).unwrap();
    let created_on: Vec<Value> =
        created.iter().map(|item| everdo.row(id_of(item))["created_on"].clone()).collect();
    assert_eq!(created_on, [NOW - 2, NOW - 1, NOW]);
    let next = everdo.service().list_items(&Default::default()).unwrap();
    assert_includes(next, json!({ "items": [{ "title": "step 0" }] }));
}

#[test]
fn a_dropped_project_mentions_the_free_version_limit() {
    let everdo = FakeEverdo::new();
    everdo.ignore_imports.store(true, Ordering::Relaxed);
    assert_fails(create(&everdo, json!([{ "title": "P", "type": "project" }])), "5 projects");
}

#[test]
fn a_silent_import_failure_is_reported() {
    let everdo = FakeEverdo::new();
    let id = everdo.add_item("A1", "x", json!({}));
    everdo.ignore_imports.store(true, Ordering::Relaxed);
    assert_fails(update(&everdo, json!({ "id": id, "title": "y" })), "do not show the change");
}

#[test]
fn an_unknown_tag_is_an_error_by_default() {
    let everdo = FakeEverdo::new();
    assert_fails(create(&everdo, json!([{ "title": "x", "tags": ["travle"] }])), "travle");
    assert_eq!(everdo.import_count(), 0);
}

#[test]
fn waiting_for_creates_a_contact() {
    let everdo = FakeEverdo::new();
    let items = json!([{ "title": "Reply", "waiting_for": "Bob" }]);
    let created = create_with_tags(&everdo, items).unwrap().remove(0);
    assert_includes(created, json!({ "list": "waiting", "waiting_for": "Bob" }));
}

#[test]
fn inconsistent_items_are_rejected() {
    let everdo = FakeEverdo::new();
    let action = everdo.add_item("A1", "just an action", json!({}));
    for (item, reason) in [
        (json!({ "sequential": true }), "only a project"),
        (json!({ "parent_id": action }), "must be a project"),
        (json!({ "type": "project", "parent_id": action }), "cannot have a parent"),
        (json!({ "type": "project", "list": "inbox" }), "inbox"),
        (json!({ "list": "archive" }), "archived"),
    ] {
        let mut item = item;
        item["title"] = "x".into();
        assert_fails(create(&everdo, json!([item])), reason);
    }
}

#[test]
fn complete_and_reopen() {
    let everdo = FakeEverdo::new();
    let id = everdo.add_item("A1", "x", json!({ "list": "i" }));
    everdo.service().set_completed(std::slice::from_ref(&id), true).unwrap();
    // The UI leaves the list alone too.
    assert_includes(everdo.row(&id), json!({ "completed_on": NOW, "list": "i" }));
    everdo.service().set_completed(std::slice::from_ref(&id), false).unwrap();
    assert_includes(everdo.row(&id), json!({ "completed_on": null, "list": "i" }));
}

#[test]
fn reopening_an_archived_item_makes_it_active() {
    let everdo = FakeEverdo::new();
    let id = everdo.add_item("A1", "x", json!({ "list": "r", "completed_on": 5 }));
    everdo.service().set_completed(std::slice::from_ref(&id), false).unwrap();
    assert_eq!(everdo.row(&id)["list"], "a");
}

#[test]
fn repeating_templates_cannot_be_completed_and_keep_their_schedule() {
    let everdo = FakeEverdo::new();
    let schedule = json!({ "type": "Daily", "period": 1 });
    let id = everdo.add_item("A1", "x", json!({ "list": "s", "schedule": schedule }));
    let before = everdo.row(&id)["schedule"].clone();
    assert_fails(everdo.service().set_completed(std::slice::from_ref(&id), true), "repeating");
    update(&everdo, json!({ "id": id, "title": "y" })).unwrap();
    assert_eq!(everdo.row(&id)["schedule"], before);
}

#[test]
fn trash() {
    let everdo = FakeEverdo::new();
    let id = everdo.add_item("A1", "x", json!({}));
    let trashed = everdo.service().trash(&[id]).unwrap().remove(0);
    assert_includes(trashed, json!({ "list": "trash" }));
}

#[test]
fn a_batch_is_a_single_import() {
    let everdo = FakeEverdo::new();
    let ids = ["A1", "A2", "A3"].map(|id| everdo.add_item(id, id, json!({})));
    let completed = everdo.service().set_completed(&ids, true).unwrap();
    assert_eq!(completed.iter().map(id_of).collect::<Vec<_>>(), ids);
    assert_eq!(everdo.import_count(), 1);
}

#[test]
fn imports_from_parallel_sessions_take_turns() {
    let everdo = FakeEverdo::new();
    let ids = ["A1", "A2", "A3"].map(|id| everdo.add_item(id, id, json!({})));
    let running = AtomicU32::new(0);
    everdo.before_build(move |_| {
        assert_eq!(running.fetch_add(1, Ordering::SeqCst), 0);
        sleep(Duration::from_millis(20));
        running.fetch_sub(1, Ordering::SeqCst);
    });
    scope(|sessions| {
        for id in ids {
            let service = everdo.service();
            sessions.spawn(move || service.trash(&[id]).unwrap());
        }
    });
    assert_eq!(everdo.import_count(), 3);
}

#[test]
fn a_unique_id_prefix_is_accepted_and_an_ambiguous_one_is_not() {
    let everdo = FakeEverdo::new();
    everdo.add_item("ABCD1111", "one", json!({}));
    everdo.add_item("ABCD1112", "two", json!({}));
    update(&everdo, json!({ "id": "abcd1111", "title": "1" })).unwrap();
    assert_fails(update(&everdo, json!({ "id": "ABCD111", "title": "x" })), "ambiguous");
    assert_fails(update(&everdo, json!({ "id": "FFFFFFFF", "title": "x" })), "No item");
}

#[test]
fn two_updates_of_one_item_are_merged() {
    let everdo = FakeEverdo::new();
    let id = everdo.add_item("A1", "x", json!({}));
    let updates = json!([{ "id": id, "title": "y" }, { "id": id, "note": "n" }]);
    let updates: Vec<_> = serde_json::from_value(updates).unwrap();
    let updated = everdo.service().update(&updates, false).unwrap();
    let titles_by_id: HashMap<&str, &Value> =
        updated.iter().map(|item| (id_of(item), &item["title"])).collect();
    assert_eq!(updated.len(), titles_by_id.len());
    assert_includes(everdo.row(&id), json!({ "title": "y", "note": "n" }));
}

#[test]
fn an_empty_update_is_rejected() {
    let everdo = FakeEverdo::new();
    let id = everdo.add_item("A1", "x", json!({}));
    assert_fails(update(&everdo, json!({ "id": id })), "nothing to change");
}

#[test]
fn capture_uses_the_official_api() {
    let everdo = FakeEverdo::new();
    let item = everdo.service().capture("Milk", None, true).unwrap();
    assert_includes(item, json!({ "title": "Milk", "list": "inbox", "focused": true }));
    assert_eq!(everdo.import_count(), 0);
}
