use serde::de::{
    Deserialize, Deserializer, IntoDeserializer, MapAccess, Visitor,
    value::{BorrowedStrDeserializer, MapDeserializer, SeqDeserializer},
};
use serde_json::Error;

use crate::{Object, Value};

impl Object {
    /// Reads a typed wire shape from an object whose JSON has already been read.
    pub fn deserialize_as<'de, T: Deserialize<'de>>(&'de self) -> Result<T, Error> {
        T::deserialize(members(self))
    }
}

fn members<'de>(
    object: &'de Object,
) -> impl Deserializer<'de, Error = Error> + MapAccess<'de, Error = Error> {
    MapDeserializer::new(
        object
            .iter()
            .map(|(key, value)| (BorrowedStrDeserializer::new(key), WireValue(value))),
    )
}

struct WireValue<'de>(&'de Value);

impl<'de> IntoDeserializer<'de, Error> for WireValue<'de> {
    type Deserializer = Self;

    fn into_deserializer(self) -> Self {
        self
    }
}

impl<'de> Deserializer<'de> for WireValue<'de> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.0 {
            Value::Null => visitor.visit_unit(),
            Value::Bool(value) => visitor.visit_bool(*value),
            Value::Number(number) => {
                let value = number.as_f64();
                let whole = value.fract() == 0.0;
                if whole && (0.0..u64::MAX as f64).contains(&value) {
                    visitor.visit_u64(value as u64)
                } else if whole && (i64::MIN as f64..0.0).contains(&value) {
                    visitor.visit_i64(value as i64)
                } else {
                    visitor.visit_f64(value)
                }
            }
            Value::String(text) => visitor.visit_borrowed_str(text),
            Value::Array(items) => {
                visitor.visit_seq(SeqDeserializer::new(items.iter().map(WireValue)))
            }
            Value::Object(object) => visitor.visit_map(members(object)),
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.0 {
            Value::Null => visitor.visit_none(),
            _ => visitor.visit_some(self),
        }
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        match self.0 {
            Value::String(text) => visitor.visit_enum(BorrowedStrDeserializer::new(text)),
            _ => self.deserialize_any(visitor),
        }
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_unit()
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf
        unit unit_struct newtype_struct seq tuple tuple_struct map struct identifier
    }
}
