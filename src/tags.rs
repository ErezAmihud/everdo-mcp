use anyhow::{Result, bail};
use serde_json::Value;

use crate::changes::{import_tag, new_id};
use crate::database::Tag;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Contact,
    Label,
}

/// Maps tag titles to ids, collecting the ones that must be created with the import.
#[derive(Default)]
pub struct TagResolver {
    tags: Vec<Tag>,
    create_missing: bool,
    new: Vec<Tag>,
}

impl TagResolver {
    pub fn new(tags: Vec<Tag>, create_missing: bool) -> Self {
        Self { tags, create_missing, new: Vec::new() }
    }

    pub fn resolve(&mut self, title: &str, kind: Kind) -> Result<String> {
        let known = self.tags.iter().chain(&self.new).find(|tag| {
            (tag.kind == "contact") == (kind == Kind::Contact)
                && tag.title.to_lowercase() == title.to_lowercase()
        });
        if let Some(tag) = known {
            return Ok(tag.id.clone());
        }
        let kind = if kind == Kind::Contact { "contact" } else { "label" };
        if !self.create_missing {
            bail!("No {kind} titled '{title}'. Check list_tags, or pass create_missing_tags=true");
        }
        let id = new_id();
        self.new.push(Tag { id: id.clone(), title: title.into(), kind: kind.into() });
        Ok(id)
    }

    pub fn new_tag_documents(&self, now: i64) -> Vec<Value> {
        let code = |tag: &Tag| if tag.kind == "contact" { "c" } else { "l" };
        self.new.iter().map(|tag| import_tag(&tag.id, &tag.title, code(tag), now)).collect()
    }
}
