use std::collections::BTreeSet;

use trail_jcs::Value;

use crate::Error;

/// A frontmatter key: a field name or relation type name (storage spec 4.2).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key(String);

impl std::fmt::Display for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl Key {
    pub fn new(name: &str) -> Result<Self, Error> {
        let mut chars = name.chars();
        let valid = chars.next().is_some_and(|c| c.is_ascii_lowercase())
            && name.len() <= 64
            && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if valid {
            Ok(Key(name.to_owned()))
        } else {
            Err(Error::InvalidKey(name.to_owned()))
        }
    }

    pub(crate) fn fixed(name: &'static str) -> Self {
        Key(name.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Value(Value),
    List(Vec<String>),
}

/// The entries of a page's frontmatter in file order. No key occurs twice.
#[derive(Debug, Clone, PartialEq)]
pub struct Frontmatter(Vec<(Key, Entry)>);

impl Frontmatter {
    pub(crate) fn new(entries: Vec<(Key, Entry)>) -> Result<Self, Error> {
        let mut seen = BTreeSet::new();
        for (key, _) in &entries {
            if !seen.insert(key) {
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

    pub fn iter(&self) -> impl Iterator<Item = (&Key, &Entry)> {
        self.0.iter().map(|(key, entry)| (key, entry))
    }
}

/// A page as read from a file.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub frontmatter: Frontmatter,
    pub body: String,
}
