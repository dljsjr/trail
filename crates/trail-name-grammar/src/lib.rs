//! The grammar of names: `[a-z][a-z0-9_]` and at most 64 characters for field
//! names and relation types, at most 32 for type names such as an entity type
//! or a conflict kind.

use std::{borrow::Cow, fmt, str::FromStr};

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "Not a valid name: names use lowercase letters, digits, and underscores, start with a letter, and have at most 64 characters (32 for a type name)"
)]
pub struct InvalidName;

/// A name of at most `LONGEST` characters.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ident<const LONGEST: usize>(Cow<'static, str>);

/// A field name or a relation type.
pub type Name = Ident<64>;

/// An entity type or a conflict kind.
pub type TypeName = Ident<32>;

impl<const LONGEST: usize> Ident<LONGEST> {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Tests the grammar without making an owned name.
    pub const fn is_valid(text: &str) -> bool {
        let [first, rest @ ..] = text.as_bytes() else {
            return false;
        };
        if text.len() > LONGEST || !first.is_ascii_lowercase() {
            return false;
        }
        let mut rest = rest;
        while let [byte, next @ ..] = rest {
            if !(byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_') {
                return false;
            }
            rest = next;
        }
        true
    }
}

/// A parsed static name, which has no destructor during const evaluation.
#[doc(hidden)]
pub struct LiteralIdent<const LONGEST: usize>(&'static str);

impl<const LONGEST: usize> LiteralIdent<LONGEST> {
    pub const fn parse(text: &'static str) -> Option<Self> {
        if Ident::<LONGEST>::is_valid(text) {
            Some(Self(text))
        } else {
            None
        }
    }

    pub const fn into_ident(self) -> Ident<LONGEST> {
        Ident(Cow::Borrowed(self.0))
    }
}

impl<const LONGEST: usize> FromStr for Ident<LONGEST> {
    type Err = InvalidName;

    fn from_str(text: &str) -> Result<Self, InvalidName> {
        if Self::is_valid(text) {
            Ok(Self(Cow::Owned(text.to_owned())))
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
