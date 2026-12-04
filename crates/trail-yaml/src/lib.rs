//! YAML 1.2 text, read with the core schema into a mapping of JSON values
//! (storage spec 13.4).

use std::fmt;

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_saphyr::granit_parser::{Event, Parser};
use serde_saphyr::{DuplicateKeyPolicy, MergeKeyPolicy, Spanned};
use trail_jcs::Value;

/// One member of the mapping, and the line that its key is on.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub line: usize,
    pub key: String,
    pub value: Value,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("The text isn't a YAML mapping that Trail can read")]
    Invalid(#[source] Box<serde_saphyr::Error>),
    #[error("Field `{}` appears twice", .key.escape_debug())]
    DuplicateKey { line: usize, key: String },
    #[error("The value on line {line} has a YAML anchor, which Trail can't import")]
    Anchor { line: usize },
    #[error("The value on line {line} has a YAML tag, which Trail can't import")]
    Tag { line: usize },
    #[error("Line {line} has a YAML merge key, which Trail can't import")]
    MergeKey { line: usize },
}

/// The entries of `text`, in file order. Text with no content has none.
pub fn read_mapping(text: &str) -> Result<Vec<Entry>, Error> {
    refuse_anchors_and_tags(text)?;
    let options = serde_saphyr::options! {
        strict_booleans: true,
        underscored_numbers_as_strings: true,
        duplicate_keys: DuplicateKeyPolicy::Error,
        merge_keys: MergeKeyPolicy::Error,
        with_snippet: false,
    };
    let Mapping(entries) = serde_saphyr::from_str_with_options(text, options).map_err(refusal)?;
    Ok(entries)
}

/// The library's options let through an anchor that no alias uses, and the
/// standard tags, so these are found in the events of its parser.
fn refuse_anchors_and_tags(text: &str) -> Result<(), Error> {
    // What isn't YAML ends the events; the reading that follows reports it.
    for (event, span) in Parser::new_from_str(text).map_while(Result::ok) {
        let (anchor, tag) = match event {
            Event::Scalar(_, _, anchor, tag)
            | Event::SequenceStart(_, anchor, tag)
            | Event::MappingStart(_, anchor, tag) => (anchor, tag),
            _ => continue,
        };
        let line = span.start.line();
        if anchor != 0 {
            return Err(Error::Anchor { line });
        }
        if tag.is_some() {
            return Err(Error::Tag { line });
        }
    }
    Ok(())
}

/// Trail's own refusals for those whose messages from the library name its
/// options.
fn refusal(source: serde_saphyr::Error) -> Error {
    match source {
        serde_saphyr::Error::DuplicateMappingKey {
            key: Some(key),
            location,
        } => Error::DuplicateKey {
            line: location.line() as usize,
            key,
        },
        serde_saphyr::Error::MergeKeyNotAllowed { location } => Error::MergeKey {
            line: location.line() as usize,
        },
        other => Error::Invalid(Box::new(other)),
    }
}

struct Mapping(Vec<Entry>);

impl<'de> Deserialize<'de> for Mapping {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(Entries)
    }
}

struct Entries;

impl<'de> Visitor<'de> for Entries {
    type Value = Mapping;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a mapping")
    }

    fn visit_unit<E>(self) -> Result<Mapping, E> {
        Ok(Mapping(Vec::new()))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Mapping, A::Error> {
        let mut entries = Vec::new();
        while let Some(key) = map.next_key::<Spanned<String>>()? {
            entries.push(Entry {
                line: key.referenced.line() as usize,
                key: key.value,
                value: map.next_value()?,
            });
        }
        Ok(Mapping(entries))
    }
}
