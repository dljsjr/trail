use std::{cell::Cell, fmt};

use serde::de::{Deserialize, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};

use crate::depth::enter;
use crate::{Error, Number, Object, Value, canonicalize};

/// Parses `input` like [`parse`] and requires it to be the canonical
/// serialization of the value it holds (storage spec 3.2).
pub fn parse_canonical(input: &[u8]) -> Result<Value, Error> {
    let value = parse(input)?;
    if canonicalize(&value)? != input {
        return Err(Error::NotCanonical);
    }
    Ok(value)
}

/// Parses `input` as one JSON text (RFC 8259) that is also I-JSON (RFC 7493).
pub fn parse(input: &[u8]) -> Result<Value, Error> {
    let text = std::str::from_utf8(input).map_err(|_| Error::InvalidUtf8)?;
    let mut json = serde_json::Deserializer::from_str(text);
    // Serde's default limit leaves room for only 127 containers.
    json.disable_recursion_limit();
    let invalid = Cell::new(None);
    let value = Input {
        depth: 0,
        invalid: &invalid,
    }
    .deserialize(&mut json)
    .map_err(|source| invalid.into_inner().unwrap_or(Error::Decode(source)))?;
    json.end().map_err(Error::Decode)?;
    Ok(value)
}

/// Deserializes a present member as `T`; use a Serde default for absence.
pub fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

impl<'de> Deserialize<'de> for Value {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Input {
            depth: 0,
            invalid: &Cell::new(None),
        }
        .deserialize(deserializer)
    }
}

#[derive(Clone, Copy)]
struct Input<'a> {
    depth: usize,
    invalid: &'a Cell<Option<Error>>,
}

impl Input<'_> {
    fn reject<E: serde::de::Error>(self, invalid: Error) -> E {
        let error = E::custom(&invalid);
        self.invalid.set(Some(invalid));
        error
    }

    fn deeper<E: serde::de::Error>(self) -> Result<Self, E> {
        let depth = enter(self.depth).map_err(|error| self.reject(error))?;
        Ok(Self { depth, ..self })
    }
}

impl<'de> DeserializeSeed<'de> for Input<'_> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Input<'_> {
    type Value = Value;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E: serde::de::Error>(self, value: bool) -> Result<Value, E> {
        Ok(Value::Bool(value))
    }

    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Value, E> {
        Ok(Value::String(value.to_owned()))
    }

    fn visit_string<E: serde::de::Error>(self, value: String) -> Result<Value, E> {
        Ok(Value::String(value))
    }

    fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Value, E> {
        self.visit_f64(value as f64)
    }

    fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Value, E> {
        self.visit_f64(value as f64)
    }

    fn visit_f64<E: serde::de::Error>(self, value: f64) -> Result<Value, E> {
        Number::new(value)
            .map(Value::Number)
            .ok_or_else(|| E::custom("The number is too large"))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut array: A) -> Result<Value, A::Error> {
        let inner = self.deeper()?;
        let mut items = Vec::new();
        while let Some(item) = array.next_element_seed(inner)? {
            items.push(item);
        }
        Ok(Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let inner = self.deeper()?;
        let mut members = Vec::new();
        while let Some(name) = map.next_key::<String>()? {
            members.push((name, map.next_value_seed(inner)?));
        }
        Object::new(members)
            .map(Value::Object)
            .map_err(|error| self.reject(error))
    }
}
