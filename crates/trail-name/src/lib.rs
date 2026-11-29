//! The name grammar of the storage spec: `[a-z][a-z0-9_]` and at most 64
//! characters for field names and relation types (spec 4.2), at most 32 for
//! type names such as an entity type or a conflict kind (spec 3.1, 4.9).

use std::fmt;
use std::str::FromStr;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "This is not a valid name. A name starts with a lowercase letter and has only lowercase letters, digits, and underscores. It has at most 64 characters, or 32 for a type name."
)]
pub struct InvalidName;

/// A name of at most `LONGEST` characters. It is built only by parsing.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ident<const LONGEST: usize>(String);

/// A field name or a relation type (storage spec 4.2).
pub type Name = Ident<64>;

/// An entity type or a conflict kind (storage spec 3.1, 4.9).
pub type TypeName = Ident<32>;

impl<const LONGEST: usize> Ident<LONGEST> {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<const LONGEST: usize> FromStr for Ident<LONGEST> {
    type Err = InvalidName;

    fn from_str(text: &str) -> Result<Self, InvalidName> {
        let mut chars = text.chars();
        let valid = chars.next().is_some_and(|c| c.is_ascii_lowercase())
            && text.len() <= LONGEST
            && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if valid {
            Ok(Ident(text.to_owned()))
        } else {
            Err(InvalidName)
        }
    }
}

impl<const LONGEST: usize> fmt::Display for Ident<LONGEST> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
