// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod conflicts;
mod lists;
mod messages;
mod parse;
mod roundtrip;
mod structure;
mod write;
mod yaml;

use trail_id::OpId;
use trail_jcs::Value;
use trail_schema::{Schema, TaskKind};
use trail_task_md::{Error, FieldLine, ParsedFile, SpelledId, WrittenValue, parse_task};

/// Reads a task file whose body wasn't in conflict.
fn parse(text: &str) -> Result<ParsedFile, Error> {
    parse_task(text, &Schema::format_1(), None)
}

/// The value of the field `name`, if the file gives it one.
fn field<'a>(file: &'a ParsedFile, name: &str) -> Option<&'a Value> {
    match file.fields.get(&name.parse().unwrap())? {
        FieldLine::Plain(value) => Some(value),
        FieldLine::Block(_) => None,
    }
}

/// The tasks that the file lists under the relation type `name`, as text.
fn peers(file: &ParsedFile, name: &str) -> Option<Vec<String>> {
    let peers = file.relations.get(&name.parse().unwrap())?;
    Some(peers.iter().map(ToString::to_string).collect())
}

fn string(text: &str) -> Value {
    Value::String(text.to_owned())
}

fn shown(value: Value) -> FieldLine<WrittenValue> {
    FieldLine::Plain(WrittenValue::Json(value))
}

fn spelled(spelling: impl Into<String>) -> SpelledId {
    let spelling = spelling.into();
    SpelledId {
        id: OpId::of(spelling.as_bytes()).into(),
        spelling,
    }
}

fn kind(spelling: &str) -> TaskKind {
    Schema::format_1().parse_task_kind(spelling).unwrap()
}
