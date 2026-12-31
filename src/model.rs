//! Vocabulary shared by the tools, and its mapping to Everdo's documented JSON codes.
//!
//! Codes: https://everdo.net/docs/advanced/json
//!
//! Doc comments on fields are the descriptions that the model sees.

use garde::Validate;
use schemars::JsonSchema;
use serde::Deserialize;

pub const TYPE_CODES: &[(&str, &str)] =
    &[("action", "a"), ("project", "p"), ("notebook", "l"), ("note", "n")];
pub const LIST_CODES: &[(&str, &str)] = &[
    ("inbox", "i"),
    ("next", "a"),
    ("active", "a"),
    ("waiting", "w"),
    ("scheduled", "s"),
    ("someday", "m"),
    ("trash", "d"),
    ("archive", "r"),
];
pub const TAG_TYPE_CODES: &[(&str, &str)] = &[("area", "a"), ("contact", "c"), ("label", "l")];
pub const ENERGY_NAMES: [&str; 3] = ["low", "medium", "high"];

pub fn name_of(codes: &[(&'static str, &str)], code: &str) -> Option<&'static str> {
    codes.iter().find(|(_, known)| *known == code).map(|(name, _)| *name)
}

pub fn list_name(list: &str, item_type: &str) -> Option<&'static str> {
    if list == "a" && item_type != "a" { Some("active") } else { name_of(LIST_CODES, list) }
}

#[derive(Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ItemType {
    #[default]
    Action,
    Project,
    Notebook,
    Note,
}

impl ItemType {
    pub fn code(self) -> &'static str {
        match self {
            Self::Action => "a",
            Self::Project => "p",
            Self::Notebook => "l",
            Self::Note => "n",
        }
    }
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum List {
    Inbox,
    Next,
    Active,
    Waiting,
    Scheduled,
    Someday,
    Trash,
    Archive,
}

impl List {
    pub fn code(self) -> &'static str {
        match self {
            Self::Inbox => "i",
            Self::Next | Self::Active => "a",
            Self::Waiting => "w",
            Self::Scheduled => "s",
            Self::Someday => "m",
            Self::Trash => "d",
            Self::Archive => "r",
        }
    }
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Energy {
    Low = 1,
    Medium,
    High,
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Clearable {
    Note,
    DueDate,
    StartDate,
    TimeMinutes,
    Energy,
    ParentId,
    Tags,
    WaitingFor,
}

impl Clearable {
    /// The import field behind the name.
    pub fn column(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::DueDate => "due_date",
            Self::StartDate => "start_date",
            Self::TimeMinutes => "time",
            Self::Energy => "energy",
            Self::ParentId => "parent_id",
            Self::Tags => "tags",
            Self::WaitingFor => "contact_id",
        }
    }
}

#[derive(Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum View {
    Inbox,
    #[default]
    Next,
    Waiting,
    Scheduled,
    Someday,
    Focus,
    Projects,
    Notebooks,
    Done,
    Trash,
    All,
}

// Models often send null for fields they mean to leave out, hence all the options.
#[derive(Deserialize, JsonSchema, Validate)]
#[garde(allow_unvalidated)]
pub struct ItemFields {
    /// Markdown description
    pub note: Option<String>,
    /// 'next' for actions; projects, notebooks and notes use 'active'
    pub list: Option<List>,
    /// Project id (actions) or notebook id (notes)
    pub parent_id: Option<String>,
    /// Tag titles. Replaces the whole tag list
    pub tags: Option<Vec<String>>,
    /// Contact name; moves the item to 'waiting'
    pub waiting_for: Option<String>,
    /// YYYY-MM-DD
    pub due_date: Option<String>,
    /// YYYY-MM-DD; moves the item to 'scheduled'
    pub start_date: Option<String>,
    /// Time estimate
    #[garde(range(min = 1))]
    #[schemars(range(min = 1))]
    pub time_minutes: Option<i64>,
    pub energy: Option<Energy>,
    pub focused: Option<bool>,
    /// Projects only: show one action at a time in Next. Default for new projects
    pub sequential: Option<bool>,
}

#[derive(Deserialize, JsonSchema, Validate)]
#[serde(deny_unknown_fields)]
#[garde(allow_unvalidated)]
pub struct NewItem {
    #[garde(length(chars, min = 1, max = 255))]
    #[schemars(length(min = 1, max = 255))]
    pub title: String,
    #[serde(default, rename = "type")]
    pub item_type: ItemType,
    #[garde(dive)]
    #[serde(flatten)]
    pub fields: ItemFields,
}

/// Fields left out stay unchanged. Use `clear` to empty a field.
#[derive(Deserialize, JsonSchema, Validate)]
#[serde(deny_unknown_fields)]
#[garde(allow_unvalidated)]
pub struct ItemUpdate {
    /// Item id, or an unambiguous prefix of one
    pub id: String,
    #[garde(length(chars, min = 1, max = 255))]
    #[schemars(length(min = 1, max = 255))]
    pub title: Option<String>,
    #[serde(default)]
    pub clear: Vec<Clearable>,
    #[garde(dive)]
    #[serde(flatten)]
    pub fields: ItemFields,
}

#[derive(Deserialize, JsonSchema, Validate)]
#[serde(default, deny_unknown_fields)]
#[garde(allow_unvalidated)]
pub struct ListQuery {
    pub view: View,
    /// Project/notebook id or title
    pub project: Option<String>,
    /// Tag or contact title
    pub tag: Option<String>,
    /// Text in the title or note
    pub query: Option<String>,
    #[garde(range(min = 1, max = 500))]
    #[schemars(range(min = 1, max = 500))]
    pub limit: i64,
    #[garde(range(min = 0))]
    #[schemars(range(min = 0))]
    pub offset: i64,
}

impl Default for ListQuery {
    fn default() -> Self {
        Self { view: View::Next, project: None, tag: None, query: None, limit: 50, offset: 0 }
    }
}
