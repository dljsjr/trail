use std::{cell::Cell, fmt};

use serde::de::{Deserialize, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};

use crate::{Error, Number, Object, Value};
use crate::{
    canonical::{Cursor, Name},
    depth::enter,
    serialize::number_text,
};

/// Parses `input` as one JSON text (RFC 8259) that is also I-JSON (RFC 7493).
pub fn parse(input: &[u8]) -> Result<Value, Error> {
    parse_input::<false>(input)
}

/// Parses `input` like [`parse`] and requires its exact canonical spelling.
pub fn parse_canonical(input: &[u8]) -> Result<Value, Error> {
    parse_input::<true>(input)
}

fn parse_input<const CHECK: bool>(input: &[u8]) -> Result<Value, Error> {
    let text = std::str::from_utf8(input).map_err(|_| Error::InvalidUtf8)?;
    let mut json = serde_json::Deserializer::from_str(text);
    // Serde's default limit leaves room for only 127 containers.
    json.disable_recursion_limit();
    let invalid = Cell::new(None);
    let canonical = Cursor::new(CHECK.then_some(text));
    let value = Input::<CHECK> {
        depth: 0,
        invalid: &invalid,
        canonical: &canonical,
    }
    .deserialize(&mut json)
    .map_err(|source| invalid.into_inner().unwrap_or(Error::Decode(source)))?;
    json.end().map_err(Error::Decode)?;
    if CHECK && !canonical.at_end() {
        return Err(Error::NotCanonical);
    }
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
        Input::<false> {
            depth: 0,
            invalid: &Cell::new(None),
            canonical: &Cursor::new(None),
        }
        .deserialize(deserializer)
    }
}

#[derive(Clone, Copy)]
struct Input<'a, 'input, const CHECK: bool> {
    depth: usize,
    invalid: &'a Cell<Option<Error>>,
    canonical: &'a Cursor<'input>,
}

impl<const CHECK: bool> Input<'_, '_, CHECK> {
    fn token(self, text: &str) {
        if CHECK {
            self.canonical.token(text);
        }
    }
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

impl<'de, const CHECK: bool> DeserializeSeed<'de> for Input<'_, '_, CHECK> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de, const CHECK: bool> Visitor<'de> for Input<'_, '_, CHECK> {
    type Value = Value;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<Value, E> {
        self.token("null");
        Ok(Value::Null)
    }

    fn visit_bool<E: serde::de::Error>(self, value: bool) -> Result<Value, E> {
        self.token(if value { "true" } else { "false" });
        Ok(Value::Bool(value))
    }

    fn visit_borrowed_str<E: serde::de::Error>(self, value: &'de str) -> Result<Value, E> {
        if CHECK {
            self.canonical.unescaped(value);
        }
        Ok(Value::String(value.to_owned()))
    }

    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Value, E> {
        if CHECK {
            self.canonical.escaped(value);
        }
        Ok(Value::String(value.to_owned()))
    }

    fn visit_string<E: serde::de::Error>(self, value: String) -> Result<Value, E> {
        if CHECK {
            self.canonical.escaped(&value);
        }
        Ok(Value::String(value))
    }

    fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Value, E> {
        self.visit_f64(value as f64)
    }

    fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Value, E> {
        self.visit_f64(value as f64)
    }

    fn visit_f64<E: serde::de::Error>(self, value: f64) -> Result<Value, E> {
        let number = Number::new(value).ok_or_else(|| E::custom("The number is too large"))?;
        if CHECK {
            self.canonical
                .token(number_text(&mut ryu_js::Buffer::new(), number));
        }
        Ok(Value::Number(number))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut array: A) -> Result<Value, A::Error> {
        let inner = self.deeper()?;
        self.token("[");
        let mut items = Vec::new();
        while let Some(item) = array.next_element_seed(inner)? {
            items.push(item);
            if CHECK {
                self.canonical.comma();
            }
        }
        self.token("]");
        Ok(Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let inner = self.deeper()?;
        self.token("{");
        let mut members: Vec<(String, Value)> = Vec::new();
        loop {
            let name = if CHECK {
                map.next_key_seed(Name(self.canonical))?
            } else {
                map.next_key()?
            };
            let Some(name) = name else {
                break;
            };
            if CHECK {
                if let Some((previous, _)) = members.last() {
                    self.canonical.member(previous, &name);
                }
                self.token(":");
            }
            members.push((name, map.next_value_seed(inner)?));
            if CHECK {
                self.canonical.comma();
            }
        }
        self.token("}");
        Object::new(members)
            .map(Value::Object)
            .map_err(|error| self.reject(error))
    }
}
