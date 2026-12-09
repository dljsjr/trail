use std::fmt;
use std::str::FromStr;

use trail_name_grammar::{InvalidName, LiteralIdent, Name};

/// Names that task files use for other purposes. The relation types of format 1
/// are among them, so a field never equals one.
const fn reserved(text: &str) -> bool {
    matches!(
        text.as_bytes(),
        b"body"
            | b"created_at"
            | b"kind"
            | b"parent"
            | b"project"
            | b"updated_at"
            | b"blocked_by"
            | b"depends_on"
            | b"related"
    )
}

/// The name of a field: a name that is not reserved.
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
    #[error("The name `{0}` is reserved")]
    Reserved(String),
}

impl FromStr for FieldName {
    type Err = InvalidFieldName;

    fn from_str(text: &str) -> Result<Self, InvalidFieldName> {
        if reserved(text) {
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

/// The type of a relation. Types beyond the three of format 1 are accepted.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RelationType(Name);

impl RelationType {
    #[doc(hidden)]
    pub const fn from_literal(name: LiteralIdent<64>) -> Self {
        Self(name.into_ident())
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// The relation's name as a label, such as `Blocked by`.
    pub fn label(&self) -> String {
        let mut label = self.as_str().replace('_', " ");
        // A checked relation always starts with an ASCII letter.
        label[..1].make_ascii_uppercase();
        label
    }
}

impl AsRef<Name> for RelationType {
    fn as_ref(&self) -> &Name {
        &self.0
    }
}

impl From<Name> for RelationType {
    fn from(name: Name) -> Self {
        Self(name)
    }
}

impl FromStr for RelationType {
    type Err = InvalidName;

    fn from_str(text: &str) -> Result<Self, InvalidName> {
        text.parse::<Name>().map(Self::from)
    }
}

impl fmt::Display for RelationType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A checked field name literal.
#[doc(hidden)]
pub struct FieldNameLiteral(LiteralIdent<64>);

impl FieldNameLiteral {
    pub const fn parse(text: &'static str) -> Option<Self> {
        if reserved(text) {
            return None;
        }
        match LiteralIdent::parse(text) {
            Some(name) => Some(Self(name)),
            None => None,
        }
    }

    pub const fn into_name(self) -> FieldName {
        FieldName(self.0.into_ident())
    }
}

/// A relation name whose spelling the compiler checks.
#[macro_export]
macro_rules! relation_type {
    ($name:literal) => {
        const {
            match $crate::LiteralIdent::parse($name) {
                Some(name) => $crate::RelationType::from_literal(name),
                None => panic!("invalid relation name"),
            }
        }
    };
}

/// A field name whose spelling the compiler checks.
#[macro_export]
macro_rules! field_name {
    ($name:literal) => {
        const {
            match $crate::FieldNameLiteral::parse($name) {
                Some(name) => name.into_name(),
                None => panic!("invalid field name"),
            }
        }
    };
}
