//! GTD operations, independent of MCP and of how Everdo is driven.

use std::collections::HashMap;
use std::fs::File;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use chrono::Utc;
use serde_json::{Value, json};

use crate::changes::{Fields, import_item, new_id, number, text};
use crate::database::{EverdoDatabase, Tag};
use crate::dates::to_epoch;
use crate::log::log;
use crate::model::{ItemFields, ItemUpdate, ListQuery, NewItem, TYPE_CODES, name_of};
use crate::tags::{Kind, TagResolver};

pub trait JsonImporter: Send + Sync {
    /// Imports the document returned by `build`, calling it as late as possible.
    /// `confirm` returns once Everdo has stored the document, or fails.
    fn run(
        &self,
        build: &dyn Fn() -> Result<Value>,
        confirm: &dyn Fn() -> Result<()>,
    ) -> Result<()>;
}

pub trait Inbox: Send + Sync {
    /// Creates an inbox item and returns its id.
    fn add(&self, title: &str, note: Option<&str>, focused: bool) -> Result<String>;
}

pub struct EverdoService {
    pub database: EverdoDatabase,
    pub importer: Box<dyn JsonImporter>,
    pub inbox: Box<dyn Inbox>,
    pub lock_path: PathBuf,
    /// Unix time in whole seconds.
    pub clock: fn() -> i64,
    pub confirm_timeout: Duration,
}

pub const CONFIRM_TIMEOUT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(100);

pub fn system_clock() -> i64 {
    Utc::now().timestamp()
}

/// Items to write, in the order of the request.
#[derive(Default)]
struct Batch {
    ids: Vec<String>,
    changes: HashMap<String, Fields>,
    new_rows: HashMap<String, Fields>,
    tags: TagResolver,
}

impl Batch {
    fn change(&mut self, id: String, fields: Fields) {
        if !self.changes.contains_key(&id) {
            self.ids.push(id.clone());
        }
        self.changes.entry(id).or_default().extend(fields);
    }
}

impl EverdoService {
    pub fn list_items(&self, query: &ListQuery) -> Result<Value> {
        self.database.list_items(query)
    }

    pub fn get(&self, id: &str) -> Result<Fields> {
        self.database.get(&self.database.resolve_id(id)?)
    }

    pub fn tags(&self) -> Result<Vec<Tag>> {
        self.database.tags()
    }

    pub fn seconds_since_last_sync(&self) -> Result<Option<i64>> {
        Ok(self.database.last_sync()?.map(|last| ((self.clock)() - last).max(0)))
    }

    pub fn capture(&self, title: &str, note: Option<&str>, focused: bool) -> Result<Fields> {
        self.database.get(&self.inbox.add(title, note, focused)?)
    }

    pub fn create(&self, items: &[NewItem], create_missing_tags: bool) -> Result<Vec<Fields>> {
        let mut batch = self.batch_with_tags(create_missing_tags)?;
        let now = (self.clock)();
        for (item, age) in items.iter().zip((0..items.len() as i64).rev()) {
            let id = new_id();
            let type_code = item.item_type.code();
            let row = json!({
                "id": id,
                "title": item.title,
                "type": type_code,
                "list": if type_code == "a" { "i" } else { "a" },
                // Everdo orders siblings by creation time, in whole seconds.
                "created_on": now - age,
                "is_focused": 0,
                "num_parallel_actions": (type_code == "p").then_some(1),
                "tags": [],
            });
            batch.new_rows.insert(id.clone(), serde_json::from_value(row)?);
            let mut fields = Fields::from_iter([("title".into(), item.title.clone().into())]);
            fields.extend(self.field_changes(&item.fields, &mut batch.tags)?);
            batch.change(id, fields);
        }
        self.write(&batch)
    }

    pub fn update(&self, updates: &[ItemUpdate], create_missing_tags: bool) -> Result<Vec<Fields>> {
        let mut batch = self.batch_with_tags(create_missing_tags)?;
        for update in updates {
            let mut fields = Fields::new();
            for column in update.clear.iter().map(|name| name.column()) {
                let empty = if column == "tags" { json!([]) } else { Value::Null };
                fields.insert(column.into(), empty);
            }
            if let Some(title) = &update.title {
                fields.insert("title".into(), title.clone().into());
            }
            fields.extend(self.field_changes(&update.fields, &mut batch.tags)?);
            if fields.is_empty() {
                bail!("Update for '{}' has nothing to change", update.id);
            }
            batch.change(self.database.resolve_id(&update.id)?, fields);
        }
        self.write(&batch)
    }

    pub fn set_completed(&self, ids: &[String], completed: bool) -> Result<Vec<Fields>> {
        let ids = self.resolve_ids(ids)?;
        let rows = self.database.rows(ids.iter().map(String::as_str))?;
        let mut batch = Batch::default();
        for id in ids {
            let row = rows.get(&id).with_context(|| format!("No item with id '{id}'"))?;
            if completed && text(row, "schedule").is_some() {
                bail!(
                    "'{}' is a repeating template; complete one of the actions it creates, \
                     or trash the template to stop repeating",
                    text(row, "title").unwrap_or_default()
                );
            }
            let completed_on = completed.then(|| (self.clock)());
            let mut fields = Fields::from_iter([("completed_on".into(), completed_on.into())]);
            if !completed && row["list"] == "r" {
                fields.insert("list".into(), "a".into());
            }
            batch.change(id, fields);
        }
        self.write(&batch)
    }

    pub fn trash(&self, ids: &[String]) -> Result<Vec<Fields>> {
        let mut batch = Batch::default();
        for id in self.resolve_ids(ids)? {
            batch.change(id, Fields::from_iter([("list".into(), "d".into())]));
        }
        self.write(&batch)
    }

    fn resolve_ids(&self, ids: &[String]) -> Result<Vec<String>> {
        ids.iter().map(|id| self.database.resolve_id(id)).collect()
    }

    fn batch_with_tags(&self, create_missing: bool) -> Result<Batch> {
        let tags = TagResolver::new(self.database.tags()?, create_missing);
        Ok(Batch { tags, ..Batch::default() })
    }

    fn field_changes(&self, item: &ItemFields, tags: &mut TagResolver) -> Result<Fields> {
        let mut changes = Fields::new();
        let mut set = |name: &str, value: Value| changes.insert(name.to_owned(), value);
        if let Some(contact) = &item.waiting_for {
            set("contact_id", tags.resolve(contact, Kind::Contact)?.into());
            set("list", "w".into());
        }
        if let Some(date) = &item.start_date {
            set("start_date", to_epoch(date)?.into());
            set("list", "s".into());
        }
        if let Some(list) = item.list {
            set("list", list.code().into());
        }
        if let Some(note) = &item.note {
            set("note", note.clone().into());
        }
        if let Some(parent) = &item.parent_id {
            set("parent_id", self.database.resolve_id(parent)?.into());
        }
        if let Some(titles) = &item.tags {
            let mut ids: Vec<String> = Vec::new();
            for title in titles {
                let id = tags.resolve(title, Kind::Label)?;
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            set("tags", ids.into());
        }
        if let Some(date) = &item.due_date {
            set("due_date", to_epoch(date)?.into());
        }
        if let Some(minutes) = item.time_minutes {
            set("time", minutes.into());
        }
        if let Some(energy) = item.energy {
            set("energy", (energy as i64).into());
        }
        if let Some(focused) = item.focused {
            set("is_focused", i64::from(focused).into());
        }
        if let Some(sequential) = item.sequential {
            set("num_parallel_actions", sequential.then_some(1).into());
        }
        Ok(changes)
    }

    fn write(&self, batch: &Batch) -> Result<Vec<Fields>> {
        let columns = self.database.item_columns()?;
        let build = || {
            // Read again here: another computer's edit may have synced in while the import
            // dialog was opening, and a stale snapshot would silently revert it.
            let rows = self.current_rows(batch)?;
            let now = (self.clock)();
            let items = batch
                .ids
                .iter()
                .zip(&rows)
                .map(|(id, row)| import_item(row, &batch.changes[id], &columns, now))
                .collect::<Result<Vec<_>>>()?;
            Ok(json!({ "items": items, "tags": batch.tags.new_tag_documents(now) }))
        };

        self.validate(batch)?;
        self.exclusively(|| self.importer.run(&build, &|| self.confirm(batch)))?;
        log(&format!("Wrote {} item(s): {}", batch.ids.len(), batch.ids.join(", ")));
        batch.ids.iter().map(|id| self.database.get(id)).collect()
    }

    fn current_rows(&self, batch: &Batch) -> Result<Vec<Fields>> {
        let mut stored = self.database.rows(batch.ids.iter().map(String::as_str))?;
        let row = |id: &String| {
            let row = stored.remove(id).or_else(|| batch.new_rows.get(id).cloned());
            row.with_context(|| format!("Item '{id}' no longer exists"))
        };
        batch.ids.iter().map(row).collect()
    }

    /// The import accepts inconsistent data and corrupts lists later, so check first.
    fn validate(&self, batch: &Batch) -> Result<()> {
        let mut rows = self.current_rows(batch)?;
        for (id, row) in batch.ids.iter().zip(&mut rows) {
            row.extend(batch.changes[id].clone());
        }
        let parents = self.database.rows(rows.iter().filter_map(|row| text(row, "parent_id")))?;
        for row in &rows {
            if let Some(problem) = problem_with(row, &parents) {
                bail!("'{}': {problem}", text(row, "title").unwrap_or_default());
            }
        }
        Ok(())
    }

    fn confirm(&self, batch: &Batch) -> Result<()> {
        let deadline = Instant::now() + self.confirm_timeout;
        loop {
            let rows = self.database.rows(batch.ids.iter().map(String::as_str))?;
            let is_missing =
                |id: &&String| !rows.get(*id).is_some_and(|row| matches(row, &batch.changes[*id]));
            let missing: Vec<&str> =
                batch.ids.iter().filter(is_missing).map(String::as_str).collect();
            if missing.is_empty() {
                return Ok(());
            }
            if Instant::now() >= deadline {
                let hint = if batch.new_rows.values().any(|row| row["type"] == "p") {
                    " Everdo's free version silently rejects imports beyond 5 projects; \
                     complete or trash a project, or install a Pro key."
                } else {
                    ""
                };
                bail!(
                    "Everdo ran the import but these items do not show the change: {}.{hint}",
                    missing.join(", ")
                );
            }
            sleep(POLL);
        }
    }

    /// Each MCP client starts its own process, and they all share a single Everdo window.
    /// The operating system releases the lock even if its process dies.
    fn exclusively(&self, work: impl FnOnce() -> Result<()>) -> Result<()> {
        let explain = || format!("Cannot lock {}", self.lock_path.display());
        let lock = File::create(&self.lock_path).with_context(explain)?;
        lock.lock().with_context(explain)?;
        work()
    }
}

fn problem_with(row: &Fields, parents: &HashMap<String, Fields>) -> Option<String> {
    let item_type = text(row, "type").unwrap_or_default();
    let list = text(row, "list").unwrap_or_default();
    let is_dated = number(row, "start_date").is_some() || text(row, "schedule").is_some();
    if list == "i" && item_type != "a" {
        return Some("only actions can be in the inbox".into());
    }
    if list == "s" && !is_dated {
        return Some("scheduled items need a start_date".into());
    }
    if list == "r" && number(row, "completed_on").is_none() {
        return Some("only completed items can be archived".into());
    }
    if number(row, "num_parallel_actions").is_some() && item_type != "p" {
        return Some("only a project can be sequential".into());
    }
    let parent = text(row, "parent_id")?;
    let expected = match item_type {
        "a" => "p",
        "n" => "l",
        _ => {
            let name = name_of(TYPE_CODES, item_type).unwrap_or(item_type);
            return Some(format!("a {name} cannot have a parent"));
        }
    };
    let is_valid = parents.get(parent).is_some_and(|parent| parent["type"] == expected);
    let name = name_of(TYPE_CODES, expected).unwrap_or(expected);
    (!is_valid).then(|| format!("parent_id must be a {name}"))
}

fn matches(row: &Fields, changes: &Fields) -> bool {
    changes.iter().all(|(name, value)| match (name.as_str(), &row[name], value) {
        ("tags", Value::Array(stored), Value::Array(wanted)) => {
            stored.len() == wanted.len() && wanted.iter().all(|tag| stored.contains(tag))
        }
        (_, stored, wanted) => stored == wanted,
    })
}
