use std::fmt;
use std::str::FromStr;

use trail_name::{InvalidName, Name};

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

/// The name of a field: a name that is not reserved (storage spec 4.2).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FieldName(Name);

impl FieldName {
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl AsRef<Name> for FieldName {
    fn as_ref(&self) -> &Name {
        &self.0
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum InvalidFieldName {
    #[error(transparent)]
    Name(#[from] InvalidName),
    #[error("The name {0:?} is reserved: the task files use it for another purpose.")]
    Reserved(String),
}

impl FromStr for FieldName {
    type Err = InvalidFieldName;

    fn from_str(text: &str) -> Result<Self, InvalidFieldName> {
        if RESERVED.contains(&text) {
            return Err(InvalidFieldName::Reserved(text.to_owned()));
        }
        Ok(FieldName(text.parse()?))
    }
}

impl fmt::Display for FieldName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// The type of a relation (storage spec 4.2). Types beyond the three of
/// format 1 are accepted.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RelationType(Name);

impl RelationType {
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl AsRef<Name> for RelationType {
    fn as_ref(&self) -> &Name {
        &self.0
    }
}

impl FromStr for RelationType {
    type Err = InvalidName;

    fn from_str(text: &str) -> Result<Self, InvalidName> {
        text.parse().map(RelationType)
    }
}

impl fmt::Display for RelationType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
