use std::collections::BTreeSet;

use trail_jcs::Value;
use trail_name_grammar::Name;
use trail_schema::fields;

use crate::{Error, ParsedBlock};

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Slot<'a> {
    Title,
    Project,
    Kind,
    Parent,
    Field(&'a str),
    Created,
    Updated,
    Relation(&'a str),
}

impl<'a> Slot<'a> {
    pub(crate) fn of(key: &'a str, task: bool, relation: bool) -> Self {
        if relation {
            return Self::Relation(key);
        }
        match (task, key) {
            (true, key) if key == fields::TITLE.as_str() => Self::Title,
            (true, "project") => Self::Project,
            (true, "kind") => Self::Kind,
            (true, "parent") => Self::Parent,
            (_, "created_at") => Self::Created,
            (_, "updated_at") => Self::Updated,
            _ => Self::Field(key),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Value(Value),
    List(Vec<String>),
}

/// The entries of a file's frontmatter in file order. No key occurs twice.
#[derive(Debug, Clone, PartialEq)]
pub struct Frontmatter(Vec<(Name, Entry)>);

impl Frontmatter {
    pub(crate) fn new<'a>(
        entries: Vec<(Name, Entry)>,
        block_keys: impl IntoIterator<Item = &'a str>,
    ) -> Result<Self, Error> {
        let mut seen = BTreeSet::new();
        for key in block_keys {
            if !seen.insert(key) {
                return Err(Error::DuplicateKey(key.to_owned()));
            }
        }
        for (key, _) in &entries {
            if !seen.insert(key.as_str()) {
                return Err(Error::DuplicateKey(key.as_str().to_owned()));
            }
        }
        Ok(Frontmatter(entries))
    }

    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.0
            .iter()
            .find(|(k, _)| k.as_str() == key)
            .map(|(_, e)| e)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Name, &Entry)> {
        self.0.iter().map(|(key, entry)| (key, entry))
    }
}

/// A task or project file as read from the working tree.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedFile {
    pub frontmatter: Frontmatter,
    pub body: String,
    pub blocks: Vec<ParsedBlock>,
}
