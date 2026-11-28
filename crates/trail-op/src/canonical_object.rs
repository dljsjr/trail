use trail_jcs::{Object, Value, canonicalize_object, parse_canonical};

use crate::Error;

/// A JSON object kept as its canonical bytes, such as a payload: storage
/// never decodes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalObject(Vec<u8>);

impl TryFrom<&Object> for CanonicalObject {
    type Error = Error;

    fn try_from(object: &Object) -> Result<Self, Error> {
        Ok(Self(canonicalize_object(object)?))
    }
}

impl CanonicalObject {
    /// Takes bytes that are the canonical serialization of a JSON object.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        match parse_canonical(bytes)? {
            Value::Object(_) => Ok(CanonicalObject(bytes.to_vec())),
            _ => Err(Error::NotAnObject),
        }
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub(crate) fn of(object: &Object) -> Self {
        CanonicalObject(
            canonicalize_object(object).expect("a part of a parsed record is not deeper than it"),
        )
    }
}
