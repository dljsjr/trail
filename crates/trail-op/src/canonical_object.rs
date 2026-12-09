use trail_jcs::{Object, Value, canonicalize_object, parse_canonical};

use crate::Error;

/// A checked JSON object, such as an operation's payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalObject(Object);

impl TryFrom<Object> for CanonicalObject {
    type Error = Error;

    fn try_from(object: Object) -> Result<Self, Error> {
        object.check_depth()?;
        Ok(Self(object))
    }
}

impl CanonicalObject {
    pub(crate) fn from_member(value: Value) -> Result<Self, Error> {
        let Value::Object(object) = value else {
            return Err(Error::WrongForm {
                member: "payload",
                expected: "an object",
            });
        };
        Ok(Self(object))
    }

    /// Takes bytes that are the canonical serialization of a JSON object.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        match parse_canonical(bytes)? {
            Value::Object(object) => Ok(Self(object)),
            _ => Err(Error::NotAnObject),
        }
    }

    pub fn object(&self) -> &Object {
        &self.0
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        Ok(canonicalize_object(&self.0)?)
    }
}
