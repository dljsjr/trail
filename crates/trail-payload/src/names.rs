use std::fmt;
use std::str::FromStr;

/// Names that rendered files use for other purposes (storage spec 4.2). The
/// relation types of format 1 are among them, so a field never equals one.
const RESERVED: [&str; 9] = [
    "body",
    "created_at",
    "kind",
    "parent",
    "project",
    "updated_at",
    "blocked_by",
    "depends_on",
    "related",
];

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a name that the storage spec allows")]
pub struct InvalidName;

fn has_name_form(name: &str, longest: usize) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && name.len() <= longest
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// `[a-z][a-z0-9_]{0,31}` (storage spec 4.9).
pub(crate) fn is_conflict_kind(name: &str) -> bool {
    has_name_form(name, 32)
}

/// The name of a field: `[a-z][a-z0-9_]{0,63}` and not a reserved name
/// (storage spec 4.2).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FieldName(String);

impl FieldName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for FieldName {
    type Err = InvalidName;

    fn from_str(name: &str) -> Result<Self, InvalidName> {
        if has_name_form(name, 64) && !RESERVED.contains(&name) {
            Ok(FieldName(name.to_owned()))
        } else {
            Err(InvalidName)
        }
    }
}

impl fmt::Display for FieldName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The type of a relation: `[a-z][a-z0-9_]{0,63}` (storage spec 4.2). Types
/// beyond the three of format 1 are accepted.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RelationType(String);

impl RelationType {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for RelationType {
    type Err = InvalidName;

    fn from_str(name: &str) -> Result<Self, InvalidName> {
        if has_name_form(name, 64) {
            Ok(RelationType(name.to_owned()))
        } else {
            Err(InvalidName)
        }
    }
}

impl fmt::Display for RelationType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
