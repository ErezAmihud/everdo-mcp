//! An in-process stand-in for Everdo that reproduces the import behaviour measured on 1.11.15.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use everdo_mcp::changes::Fields;
use everdo_mcp::database::EverdoDatabase;
use everdo_mcp::service::{EverdoService, Inbox, JsonImporter};
use rusqlite::types::Value as Sql;
use rusqlite::{Connection, params_from_iter};
use serde_json::{Value, json};
use tempfile::TempDir;

/// 2026-12-31 10:00 UTC. The timezone, Asia/Jerusalem, comes from .cargo/config.toml.
pub const NOW: i64 = 1_798_711_200;
const ID_COLUMNS: [&str; 4] = ["id", "parent_id", "contact_id", "recurrent_task_id"];

type Hook = Box<dyn Fn(&FakeEverdo) + Send + Sync>;

pub struct FakeEverdo {
    directory: TempDir,
    pub imports: Mutex<Vec<Value>>,
    pub ignore_imports: AtomicBool,
    pub before_build: Mutex<Option<Arc<Hook>>>,
}

fn pad_id(id: &str) -> String {
    format!("{id:0<32}").to_uppercase()
}

impl FakeEverdo {
    pub fn new() -> Arc<Self> {
        let everdo = Self {
            directory: tempfile::tempdir().unwrap(),
            imports: Mutex::default(),
            ignore_imports: AtomicBool::new(false),
            before_build: Mutex::default(),
        };
        everdo.db().execute_batch(include_str!("everdo_schema.sql")).unwrap();
        Arc::new(everdo)
    }

    pub fn service(self: &Arc<Self>) -> EverdoService {
        EverdoService {
            database: EverdoDatabase::new(self.path("db")),
            importer: Box::new(Handle(self.clone())),
            inbox: Box::new(Handle(self.clone())),
            lock_path: self.path("lock"),
            clock: || NOW,
            confirm_timeout: Duration::from_millis(50),
        }
    }

    pub fn before_build(&self, hook: impl Fn(&FakeEverdo) + Send + Sync + 'static) {
        *self.before_build.lock().unwrap() = Some(Arc::new(Box::new(hook)));
    }

    /// Returns the item's full id.
    pub fn add_item(&self, id: &str, title: &str, fields: Value) -> String {
        let mut item = json!({ "id": pad_id(id), "title": title, "type": "a", "list": "a", "created_on": 1000 });
        item.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        self.load(&json!({ "items": [item], "tags": [] }));
        pad_id(id)
    }

    pub fn add_tag(&self, id: &str, title: &str, type_code: &str) -> String {
        let tag = json!({ "id": pad_id(id), "title": title, "type": type_code });
        self.load(&json!({ "items": [], "tags": [tag] }));
        pad_id(id)
    }

    /// Every column of an item, straight from the database.
    pub fn row(&self, id: &str) -> Fields {
        EverdoDatabase::new(self.path("db")).rows([id]).unwrap().remove(id).unwrap()
    }

    pub fn import_count(&self) -> usize {
        self.imports.lock().unwrap().len()
    }

    fn path(&self, name: &str) -> PathBuf {
        self.directory.path().join(name)
    }

    fn db(&self) -> Connection {
        let db = Connection::open(self.path("db")).unwrap();
        // The lookup tables behind the foreign keys are empty here.
        db.pragma_update(None, "foreign_keys", false).unwrap();
        db.pragma_update(None, "synchronous", false).unwrap();
        db
    }

    fn load(&self, document: &Value) {
        let db = self.db();
        for tag in document["tags"].as_array().unwrap() {
            replace(&db, "tag", tag.as_object().unwrap());
        }
        for item in document["items"].as_array().unwrap() {
            let mut item = item.as_object().unwrap().clone();
            let tags = item.shift_remove("tags").unwrap_or_else(|| json!([]));
            // REPLACE on purpose: real imports wipe every column the document leaves out.
            replace(&db, "item", &item);
            let id = item["id"].as_str().unwrap();
            db.execute("DELETE FROM tagitem WHERE hex(item_id) = ?", [id]).unwrap();
            for tag in tags.as_array().unwrap() {
                let link = "INSERT INTO tagitem VALUES (unhex(?), unhex(?))";
                db.execute(link, [tag.as_str().unwrap(), id]).unwrap();
            }
        }
    }
}

fn replace(db: &Connection, table: &str, values: &Fields) {
    let columns: Vec<&str> = values.keys().map(String::as_str).collect();
    let mark = |column: &&str| if ID_COLUMNS.contains(column) { "unhex(?)" } else { "?" };
    let marks: Vec<&str> = columns.iter().map(mark).collect();
    let bindings = values.values().map(|value| match value {
        Value::Null => Sql::Null,
        Value::Number(number) => Sql::Integer(number.as_i64().unwrap()),
        Value::String(text) => Sql::Text(text.clone()),
        other => Sql::Text(other.to_string()),
    });
    let sql = format!("REPLACE INTO {table} ({}) VALUES ({})", columns.join(","), marks.join(","));
    db.execute(&sql, params_from_iter(bindings)).unwrap();
}

struct Handle(Arc<FakeEverdo>);

impl JsonImporter for Handle {
    fn run(
        &self,
        build: &dyn Fn() -> Result<Value>,
        confirm: &dyn Fn() -> Result<()>,
    ) -> Result<()> {
        let hook = self.0.before_build.lock().unwrap().clone();
        if let Some(hook) = hook {
            hook(&self.0);
        }
        let document = build()?;
        if !self.0.ignore_imports.load(Ordering::Relaxed) {
            self.0.load(&document);
        }
        self.0.imports.lock().unwrap().push(document);
        confirm()
    }
}

impl Inbox for Handle {
    fn add(&self, title: &str, note: Option<&str>, focused: bool) -> Result<String> {
        let fields = json!({ "note": note, "is_focused": i64::from(focused), "list": "i" });
        Ok(self.0.add_item("CAFE", title, fields))
    }
}

/// Checks that `actual` has every field of `expected`, at any depth.
#[track_caller]
pub fn assert_includes(actual: impl Into<Value>, expected: Value) {
    let actual = actual.into();
    assert!(includes(&actual, &expected), "{actual:#}\ndoes not include\n{expected:#}");
}

fn includes(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Object(actual), Value::Object(expected)) => expected
            .iter()
            .all(|(name, value)| actual.get(name).is_some_and(|found| includes(found, value))),
        (Value::Array(actual), Value::Array(expected)) => {
            actual.len() == expected.len()
                && actual.iter().zip(expected).all(|(found, value)| includes(found, value))
        }
        _ => actual == expected,
    }
}

#[track_caller]
pub fn assert_fails<T>(result: Result<T>, reason: &str) {
    let error = format!("{:#}", result.err().expect("this should have failed"));
    assert!(error.contains(reason), "'{error}' does not mention '{reason}'");
}
