use std::{cell::Cell, fmt};

use serde::de::{DeserializeSeed, Deserializer, Visitor};

use crate::{serialize::string_escape, value::member_order};

/// Tracks the spelling of the tokens Serde has read. A mismatch sets the
/// cursor to `None`; the parser must still finish to report any I-JSON error.
pub(crate) struct Cursor<'a>(Cell<Option<&'a str>>);

impl<'a> Cursor<'a> {
    pub(crate) fn new(text: Option<&'a str>) -> Self {
        Self(Cell::new(text))
    }

    pub(crate) fn at_end(&self) -> bool {
        self.0.get() == Some("")
    }

    pub(crate) fn token(&self, expected: &str) {
        self.0
            .set(self.0.get().and_then(|text| text.strip_prefix(expected)));
    }

    pub(crate) fn comma(&self) {
        if let Some(rest) = self.0.get().and_then(|text| text.strip_prefix(',')) {
            self.0.set(Some(rest));
        }
    }

    pub(crate) fn unescaped(&self, value: &str) {
        // Serde only borrows the contents of a string when there are no
        // escapes. It has already checked its UTF-8 and its JSON spelling.
        self.0.set(self.0.get().and_then(|text| {
            text.strip_prefix('"')?
                .get(value.len()..)?
                .strip_prefix('"')
        }));
    }

    pub(crate) fn escaped(&self, value: &str) {
        self.token("\"");
        if self.0.get().is_none() {
            return;
        }
        let mut start = 0;
        for (index, ch) in value.char_indices() {
            if let Some(escape) = string_escape(ch) {
                self.token(&value[start..index]);
                self.token(escape);
                start = index + ch.len_utf8();
            }
        }
        self.token(&value[start..]);
        self.token("\"");
    }

    pub(crate) fn member(&self, previous: &str, next: &str) {
        if self.0.get().is_some() && !member_order(previous, next).is_lt() {
            self.0.set(None);
        }
    }
}

pub(crate) struct Name<'a, 'input>(pub(crate) &'a Cursor<'input>);

impl<'de> DeserializeSeed<'de> for Name<'_, '_> {
    type Value = String;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<String, D::Error> {
        deserializer.deserialize_string(self)
    }
}

impl<'de> Visitor<'de> for Name<'_, '_> {
    type Value = String;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a string")
    }

    fn visit_borrowed_str<E: serde::de::Error>(self, value: &'de str) -> Result<String, E> {
        self.0.unescaped(value);
        Ok(value.to_owned())
    }

    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<String, E> {
        self.0.escaped(value);
        Ok(value.to_owned())
    }
}
