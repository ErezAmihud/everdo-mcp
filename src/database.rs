//! Read-only access to Everdo's SQLite file.
//!
//! The developer endorses reading it while the app runs and warns against writing to it:
//! https://forum.everdo.net/t/read-only-api-features/2006

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, Params, params_from_iter};
use serde::Serialize;
use serde_json::{Value, json};

use crate::changes::{Fields, number, text};
use crate::dates::{to_iso_date, to_iso_date_time};
use crate::model::{ENERGY_NAMES, ListQuery, TAG_TYPE_CODES, TYPE_CODES, View, list_name, name_of};

#[derive(Clone, Serialize)]
pub struct Tag {
    pub id: String,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: String,
}

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const NOTE_PREVIEW_CHARS: usize = 280;

macro_rules! open_and {
    ($condition:literal) => {
        concat!("i.completed_on IS NULL AND i.list NOT IN ('d', 'r') AND ", $condition)
    };
}

const FROM_ITEMS: &str = "FROM item i
    LEFT JOIN item p ON p.id = i.parent_id
    LEFT JOIN tag c ON c.id = i.contact_id";
const DEFAULT_ORDER: &str =
    "ifnull(i.position_child, 1e9), ifnull(i.position_global, 1e9), i.created_on";

fn filter(view: View) -> &'static str {
    match view {
        View::Inbox => open_and!("i.list = 'i'"),
        // Everdo shows only the first N open actions of a project that has
        // num_parallel_actions = N.
        View::Next => open_and!(
            "i.type = 'a' AND i.list = 'a'
             AND (p.id IS NULL OR (p.list = 'a' AND p.completed_on IS NULL))
             AND (p.num_parallel_actions IS NULL OR p.num_parallel_actions > (
                SELECT count(*) FROM item s
                WHERE s.parent_id = i.parent_id AND s.id != i.id AND s.type = 'a'
                  AND s.list = 'a' AND s.completed_on IS NULL
                  AND (ifnull(s.position_child, 1e9), s.created_on, s.id)
                    < (ifnull(i.position_child, 1e9), i.created_on, i.id)))"
        ),
        View::Waiting => open_and!("i.list = 'w'"),
        View::Scheduled => open_and!("i.list = 's'"),
        View::Someday => open_and!("i.list = 'm'"),
        View::Focus => open_and!("i.is_focused = 1"),
        View::Projects => open_and!("i.type = 'p' AND i.list = 'a'"),
        View::Notebooks => open_and!("i.type = 'l'"),
        View::Done => "i.completed_on IS NOT NULL AND i.list != 'd'",
        View::Trash => "i.list = 'd'",
        View::All => open_and!("true"),
    }
}

fn order(view: View) -> &'static str {
    match view {
        View::Done => "i.completed_on DESC",
        View::Scheduled => "i.start_date",
        View::Focus => "ifnull(i.position_focus, 1e9), i.created_on",
        _ => DEFAULT_ORDER,
    }
}

pub struct EverdoDatabase {
    path: PathBuf,
}

impl EverdoDatabase {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Every column of each item, plus `tags`: exactly what an import must send back.
    pub fn rows<'a>(
        &self,
        ids: impl IntoIterator<Item = &'a str>,
    ) -> Result<HashMap<String, Fields>> {
        self.read(|db| {
            let mut found = HashMap::new();
            for id in ids {
                let mut rows = select(db, "SELECT * FROM item WHERE id = unhex(?)", [id])?;
                if let Some(mut row) = rows.pop() {
                    let tags = "SELECT tag_id FROM tagitem WHERE item_id = unhex(?)";
                    row.insert("tags".into(), column(db, tags, id)?.into());
                    found.insert(id.to_owned(), row);
                }
            }
            Ok(found)
        })
    }

    pub fn item_columns(&self) -> Result<HashSet<String>> {
        self.read(|db| {
            let mut statement = db.prepare("SELECT name FROM pragma_table_info('item')")?;
            let names = statement.query_map([], |row| row.get(0))?;
            Ok(names.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn resolve_id(&self, reference: &str) -> Result<String> {
        let prefix = reference.replace('-', "");
        let prefix = prefix.trim();
        if prefix.len() < 4 || !prefix.chars().all(|c| c.is_ascii_hexdigit()) {
            bail!("Invalid item id '{reference}': expected at least 4 hex characters");
        }
        let sql = "SELECT hex(id) FROM item WHERE hex(id) LIKE ? || '%' LIMIT 2";
        let mut matches = self.read(|db| column(db, sql, prefix))?;
        if matches.len() > 1 {
            bail!("Id '{reference}' is ambiguous; use more characters");
        }
        matches.pop().with_context(|| format!("No item with id '{reference}'"))
    }

    pub fn tags(&self) -> Result<Vec<Tag>> {
        self.read(|db| {
            let mut statement =
                db.prepare("SELECT hex(id), title, type FROM tag ORDER BY type, title")?;
            let tags = statement.query_map([], |row| {
                let code: String = row.get(2)?;
                let kind = name_of(TAG_TYPE_CODES, &code).map_or(code, str::to_owned);
                Ok(Tag { id: row.get(0)?, title: row.get(1)?, kind })
            })?;
            Ok(tags.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn last_sync(&self) -> Result<Option<i64>> {
        let sql = "SELECT max(ts) FROM sync_history";
        self.read(|db| Ok(db.query_row(sql, [], |row| row.get(0))?))
    }

    pub fn get(&self, id: &str) -> Result<Fields> {
        self.read(|db| {
            let row = select_items(db, "i.id = unhex(?)", &[id], DEFAULT_ORDER)?.pop();
            let mut item = describe(db, &row.with_context(|| format!("No item with id '{id}'"))?)?;
            let of_parent = "i.parent_id = unhex(?) AND i.list != 'd'";
            let children = select_items(db, of_parent, &[id], DEFAULT_ORDER)?;
            if !children.is_empty() {
                item.insert("children".into(), previews(db, children)?);
            }
            Ok(item)
        })
    }

    pub fn list_items(&self, query: &ListQuery) -> Result<Value> {
        self.read(|db| {
            let mut condition = filter(query.view).to_owned();
            let mut params = Vec::new();
            if let Some(project) = &query.project {
                condition += " AND i.parent_id = unhex(?)";
                params.push(find_parent(db, project)?);
            }
            if let Some(tag) = &query.tag {
                condition += " AND unhex(?) IN (SELECT i.contact_id UNION ALL
                    SELECT tag_id FROM tagitem WHERE item_id = i.id)";
                params.push(find_tag(db, tag)?);
            }
            if let Some(words) = query.query.as_ref().filter(|words| !words.is_empty()) {
                // Unlike LIKE, instr() has no wildcards to escape, but it is case-sensitive.
                condition +=
                    " AND instr(lower(i.title || char(10) || ifnull(i.note, '')), lower(?))";
                params.push(words.clone());
            }
            let params: Vec<&str> = params.iter().map(String::as_str).collect();
            let count = format!("SELECT count(*) {FROM_ITEMS} WHERE {condition}");
            let total: i64 = db.query_row(&count, params_from_iter(&params), |row| row.get(0))?;
            let ListQuery { view, limit, offset, .. } = *query;
            let order = format!("{}, i.id LIMIT {limit} OFFSET {offset}", order(view));
            let page = select_items(db, &condition, &params, &order)?;
            Ok(json!({ "total": total, "items": previews(db, page)? }))
        })
    }

    fn read<T>(&self, query: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let run = || {
            // Each read opens the file anew, so that Everdo may replace it at any time.
            let db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            db.busy_timeout(BUSY_TIMEOUT)?;
            query(&db)
        };
        run().map_err(|error| match error.downcast::<rusqlite::Error>() {
            Ok(error) => anyhow!(
                "Cannot read Everdo's database at {}: {error}. Is Everdo running?",
                self.path.display()
            ),
            Err(error) => error,
        })
    }
}

fn select(db: &Connection, sql: &str, params: impl Params) -> Result<Vec<Fields>> {
    let mut statement = db.prepare_cached(sql)?;
    let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let rows = statement.query_map(params, |row| {
        let value =
            |(index, name): (usize, &String)| Ok((name.clone(), to_json(row.get_ref(index)?)));
        columns.iter().enumerate().map(value).collect()
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn to_json(value: ValueRef) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(number) => number.into(),
        ValueRef::Real(number) => number.into(),
        ValueRef::Text(text) => String::from_utf8_lossy(text).into(),
        // Everdo's only binary columns are ids.
        ValueRef::Blob(id) => {
            id.iter().map(|byte| format!("{byte:02X}")).collect::<String>().into()
        }
    }
}

/// The single column of a query that has a single parameter.
fn column(db: &Connection, sql: &str, param: &str) -> Result<Vec<String>> {
    let mut statement = db.prepare_cached(sql)?;
    let values = statement.query_map([param], |row| {
        Ok(match to_json(row.get_ref(0)?) {
            Value::String(text) => text,
            other => other.to_string(),
        })
    })?;
    Ok(values.collect::<rusqlite::Result<_>>()?)
}

fn select_items(
    db: &Connection,
    condition: &str,
    params: &[&str],
    order: &str,
) -> Result<Vec<Fields>> {
    let sql = format!(
        "SELECT i.*, p.title AS parent_title, c.title AS contact_title
         {FROM_ITEMS} WHERE {condition} ORDER BY {order}"
    );
    select(db, &sql, params_from_iter(params))
}

fn find_parent(db: &Connection, reference: &str) -> Result<String> {
    let sql = "SELECT hex(id) FROM item WHERE type IN ('p', 'l') AND list != 'd'
        AND (hex(id) = upper(?1) OR title = ?1 COLLATE NOCASE)";
    let mut parents = column(db, sql, reference)?;
    if parents.len() > 1 {
        let ids = parents.join(", ");
        bail!("Several projects are titled '{reference}'; use an id: {ids}");
    }
    parents.pop().with_context(|| format!("No project or notebook with id or title '{reference}'"))
}

fn find_tag(db: &Connection, title: &str) -> Result<String> {
    let tags = column(db, "SELECT hex(id) FROM tag WHERE title = ? COLLATE NOCASE", title)?;
    let tag = tags.into_iter().next();
    tag.with_context(|| format!("No tag titled '{title}'; use list_tags to see them"))
}

/// The model-facing shape. Empty fields are left out to keep responses small.
fn describe(db: &Connection, row: &Fields) -> Result<Fields> {
    let id = text(row, "id").unwrap_or_default();
    let item_type = text(row, "type").unwrap_or_default();
    let tag_titles = "SELECT t.title FROM tagitem ti JOIN tag t ON t.id = ti.tag_id
        WHERE ti.item_id = unhex(?) ORDER BY t.title";
    let tags = column(db, tag_titles, id)?;
    let date = |name| row.get(name).and_then(Value::as_i64).map(to_iso_date);

    let mut item = Fields::new();
    let mut set = |name: &str, value: Option<Value>| {
        if let Some(value) = value {
            item.insert(name.to_owned(), value);
        }
    };
    set("id", Some(id.into()));
    set("title", Some(row["title"].clone()));
    set("type", name_of(TYPE_CODES, item_type).map(Value::from));
    set("list", list_name(text(row, "list").unwrap_or_default(), item_type).map(Value::from));
    set("note", text(row, "note").map(Value::from));
    let parent = text(row, "parent_id");
    set("parent", parent.map(|id| json!({ "id": id, "title": row["parent_title"] })));
    set("tags", (!tags.is_empty()).then(|| tags.into()));
    set("waiting_for", text(row, "contact_title").map(Value::from));
    set("focused", number(row, "is_focused").map(|_| true.into()));
    set("sequential", (number(row, "num_parallel_actions") == Some(1)).then(|| true.into()));
    set("due_date", date("due_date").map(Value::from));
    set("start_date", date("start_date").map(Value::from));
    set("repeats", text(row, "schedule").map(serde_json::from_str).transpose()?);
    set("time_minutes", number(row, "time").map(Value::from));
    let energy = number(row, "energy").and_then(|level| usize::try_from(level - 1).ok());
    set("energy", energy.and_then(|index| ENERGY_NAMES.get(index)).map(|name| (*name).into()));
    set("completed_on", number(row, "completed_on").map(|epoch| to_iso_date_time(epoch).into()));
    Ok(item)
}

fn previews(db: &Connection, rows: Vec<Fields>) -> Result<Value> {
    let items = rows.into_iter().map(|row| preview(db, row)).collect::<Result<Vec<_>>>()?;
    Ok(items.into())
}

fn preview(db: &Connection, mut row: Fields) -> Result<Fields> {
    let note = text(&row, "note").unwrap_or_default();
    let cut = note.char_indices().nth(NOTE_PREVIEW_CHARS).map(|(end, _)| note[..end].to_owned());
    let truncated = cut.is_some();
    if let Some(note) = cut {
        row.insert("note".into(), note.into());
    }
    let mut item = describe(db, &row)?;
    if truncated {
        item.insert("note_truncated".into(), true.into());
    }
    Ok(item)
}
