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

use trail_file_format::{Error, ParsedFile, ParsedKind, parse_task};
use trail_jcs::Value;
use trail_schema::Schema;

/// Reads a task file whose body wasn't in conflict.
fn parse(text: &str) -> Result<ParsedFile, Error> {
    parse_task(text, &Schema::format_1(), false)
}

/// The value of the field `name`, if the file gives it one.
fn field<'a>(file: &'a ParsedFile, name: &str) -> Option<&'a Value> {
    file.fields.get(&name.parse().unwrap())
}

/// The tasks that the file lists under the relation type `name`, as text.
fn peers(file: &ParsedFile, name: &str) -> Option<Vec<String>> {
    let ParsedKind::Task { relations, .. } = &file.kind else {
        panic!("not a task file");
    };
    let peers = relations.get(&name.parse().unwrap())?;
    Some(peers.iter().map(ToString::to_string).collect())
}

fn string(text: &str) -> Value {
    Value::String(text.to_owned())
}
