use std::{fmt, str::FromStr};

/// A SHA-1 Git object ID, written as 40 lowercase hexadecimal digits.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectId([u8; 20]);

impl ObjectId {
    pub const fn into_bytes(self) -> [u8; 20] {
        self.0
    }
}

impl From<[u8; 20]> for ObjectId {
    fn from(bytes: [u8; 20]) -> Self {
        Self(bytes)
    }
}

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::LowerHex::fmt(&faster_hex::Hex::new(&self.0), f)
    }
}

impl fmt::Debug for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ObjectId({self})")
    }
}

#[derive(Debug, thiserror::Error)]
#[error("Not a valid Git object ID: expected 40 lowercase hexadecimal digits")]
pub struct ParseObjectId(#[from] faster_hex::Error);

impl FromStr for ObjectId {
    type Err = ParseObjectId;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Ok(Self(faster_hex::hex_decode_array_with_case(
            text.as_bytes(),
            faster_hex::CheckCase::Lower,
        )?))
    }
}
