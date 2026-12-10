use std::{cmp::Ordering, collections::BTreeMap};

use serde::{
    Serialize, Serializer,
    de::{Deserialize, Deserializer, Error as _},
};

use crate::{Error, SpecInt};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(Number),
    String(String),
    Array(Vec<Value>),
    Object(Object),
}

impl Serialize for Value {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Null => serializer.serialize_unit(),
            Self::Bool(value) => serializer.serialize_bool(*value),
            Self::Number(value) => serializer.serialize_f64(value.as_f64()),
            Self::String(text) => serializer.serialize_str(text),
            Self::Array(items) => serializer.collect_seq(items),
            Self::Object(object) => serializer.collect_map(object.iter()),
        }
    }
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(text) => Some(text),
            _ => None,
        }
    }
}

const MAX_SAFE_INTEGER: u64 = SpecInt::MAX;

/// A finite IEEE 754 double, the only kind of number that I-JSON and JCS allow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Number(f64);

// Every constructor admits only finite numbers, so equality is reflexive.
impl Eq for Number {}

impl Number {
    pub fn new(value: f64) -> Option<Self> {
        value.is_finite().then_some(Number(value))
    }

    pub fn from_safe_integer(integer: u64) -> Option<Self> {
        (integer <= MAX_SAFE_INTEGER).then_some(Number(integer as f64))
    }

    /// The value, if it is a whole number from 0 to 2^53 − 1: the integers
    /// that every I-JSON implementation reads exactly.
    pub fn as_safe_integer(self) -> Option<u64> {
        let whole = self.0.fract() == 0.0 && (0.0..=MAX_SAFE_INTEGER as f64).contains(&self.0);
        whole.then_some(self.0 as u64)
    }

    pub fn as_f64(self) -> f64 {
        self.0
    }
}

impl From<u64> for Number {
    fn from(value: u64) -> Self {
        Self(value as f64)
    }
}

impl From<SpecInt> for Number {
    fn from(value: SpecInt) -> Self {
        value.get().into()
    }
}

/// An object whose members are unique and kept in canonical order: sorted by
/// name as UTF-16 code units (RFC 8785, 3.2.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object(Vec<(String, Value)>);

impl<'de> Deserialize<'de> for Object {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Value::deserialize(deserializer)? {
            Value::Object(object) => Ok(object),
            _ => Err(D::Error::custom("Expected a JSON object")),
        }
    }
}

/// A map's names are unique already.
impl From<BTreeMap<String, Value>> for Object {
    fn from(members: BTreeMap<String, Value>) -> Self {
        Object(in_canonical_order(members))
    }
}

impl Object {
    pub fn new(members: impl IntoIterator<Item = (String, Value)>) -> Result<Self, Error> {
        let members = in_canonical_order(members);
        if let Some(pair) = members.windows(2).find(|pair| pair[0].0 == pair[1].0) {
            return Err(Error::DuplicateMember {
                name: pair[0].0.clone(),
            });
        }
        Ok(Object(members))
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        self.0.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.0.iter().map(|(name, value)| (name.as_str(), value))
    }
}

impl IntoIterator for Object {
    type Item = (String, Value);
    type IntoIter = std::vec::IntoIter<Self::Item>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

fn in_canonical_order(members: impl IntoIterator<Item = (String, Value)>) -> Vec<(String, Value)> {
    let mut members: Vec<_> = members.into_iter().collect();
    members.sort_by(|(a, _), (b, _)| member_order(a, b));
    members
}

pub(crate) fn member_order(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}
