use serde::de::DeserializeOwned;
use serde_json::{Map, Value, map::Entry};
use serde_saphyr::granit_parser::{Event, Parser, ScalarStyle, Span, StrInput};

use crate::DataError;

type Events<'a> = Parser<'a, StrInput<'a>>;

pub(crate) fn read<T: DeserializeOwned>(yaml: &str) -> Result<T, DataError> {
    let mut events = Parser::new_from_str(yaml);
    if !matches!(event(&mut events)?.0, Event::StreamStart)
        || !matches!(event(&mut events)?.0, Event::DocumentStart(..))
        || !matches!(event(&mut events)?.0, Event::MappingStart(_, 0, None))
    {
        return Err(DataError::YamlShape);
    }
    let mut fields = Map::new();
    loop {
        let name = match event(&mut events)?.0 {
            Event::MappingEnd => break,
            Event::Scalar(name, _, 0, None) => name.into_owned(),
            _ => return Err(DataError::YamlShape),
        };
        match fields.entry(name) {
            Entry::Occupied(entry) => return Err(DataError::DuplicateField(entry.key().clone())),
            Entry::Vacant(entry) => {
                entry.insert(value(&mut events)?);
            }
        }
    }
    if !matches!(event(&mut events)?.0, Event::DocumentEnd)
        || !matches!(event(&mut events)?.0, Event::StreamEnd)
    {
        return Err(DataError::YamlShape);
    }
    serde_json::from_value(Value::Object(fields)).map_err(DataError::TaskFields)
}

fn value(events: &mut Events<'_>) -> Result<Value, DataError> {
    let (value, span) = event(events)?;
    match value {
        Event::Scalar(_, ScalarStyle::Plain, 0, None) if span.start == span.end => {
            Ok(Value::Array(Vec::new()))
        }
        Event::Scalar(text, _, 0, None) => Ok(Value::String(text.into_owned())),
        Event::SequenceStart(_, 0, None) => {
            let mut list = Vec::new();
            loop {
                match event(events)?.0 {
                    Event::SequenceEnd => return Ok(Value::Array(list)),
                    Event::Scalar(text, _, 0, None) => list.push(Value::String(text.into_owned())),
                    _ => return Err(DataError::YamlShape),
                }
            }
        }
        _ => Err(DataError::YamlShape),
    }
}

fn event<'a>(events: &mut Events<'a>) -> Result<(Event<'a>, Span), DataError> {
    events
        .next()
        .ok_or(DataError::YamlShape)?
        .map_err(|source| DataError::TaskYaml(Box::new(source)))
}
