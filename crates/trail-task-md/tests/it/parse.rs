use trail_jcs::Value;
use trail_schema::Schema;
use trail_task_md::{Body, FieldLine, ParsedLocation, ProjectReference};

use crate::{field, parse, peers, string};

const TASK_FILE: &str = "---
title: Import progress indicator
project: APP
kind: TASK
assignee: Doug Stephen
priority: MEDIUM
reporter: Doug Stephen
status: IN PROGRESS
created_at: 2026-11-27T00:00:00.000Z
updated_at: 2026-11-28T12:00:00.000Z
depends_on:
  - APP-7hd2
---

Show progress while large files import. See APP-q8w5 for the parser.
";

#[test]
fn a_task_file_reads_as_its_parts() {
    let file = parse(TASK_FILE).unwrap();

    let ParsedLocation::Lines { project, parent } = &file.location else {
        panic!("expected plain location lines");
    };
    assert_eq!(project.as_ref().map(ProjectReference::as_str), Some("APP"));
    assert_eq!(
        file.kind,
        Some(Schema::format_1().parse_task_kind("TASK").unwrap())
    );
    assert_eq!(*parent, None);
    let fields: Vec<_> = file
        .fields
        .iter()
        .map(|(name, value)| (name.as_str(), value.clone()))
        .collect();
    assert_eq!(
        fields,
        [
            ("assignee", "Doug Stephen"),
            ("priority", "MEDIUM"),
            ("reporter", "Doug Stephen"),
            ("status", "IN PROGRESS"),
            ("title", "Import progress indicator"),
        ]
        .map(|(name, value)| (name, FieldLine::Plain(string(value))))
    );
    assert_eq!(file.created_at, Some(string("2026-11-27T00:00:00.000Z")));
    assert_eq!(file.updated_at, Some(string("2026-11-28T12:00:00.000Z")));
    assert_eq!(
        peers(&file, "depends_on"),
        Some(vec!["APP-7hd2".to_owned()])
    );
    assert_eq!(
        file.body,
        Body::Plain("Show progress while large files import. See APP-q8w5 for the parser.".into())
    );
}

fn value_of(line: &str) -> Value {
    let file = parse(&format!("---\nlegacy_keys: {line}\n---\n")).unwrap();
    field(&file, "legacy_keys").unwrap().clone()
}

fn number(n: f64) -> Value {
    Value::Number(trail_jcs::Number::new(n).unwrap())
}

#[test]
fn a_plain_number_is_a_number() {
    assert_eq!(value_of("42"), number(42.0));
    assert_eq!(value_of("-1.5e3"), number(-1500.0));
}

#[test]
fn a_plain_true_or_false_is_a_boolean() {
    assert_eq!(value_of("true"), Value::Bool(true));
    assert_eq!(value_of("false"), Value::Bool(false));
}

#[test]
fn numbers_are_read_by_the_core_schema() {
    assert_eq!(value_of("012"), number(12.0));
    assert_eq!(value_of("0x1F"), number(31.0));
    assert_eq!(value_of("1_000"), string("1_000"));
}

#[test]
fn a_double_quoted_value_is_a_json_string() {
    assert_eq!(
        value_of(r#""a: \"b\"\n\u00e9""#),
        string("a: \"b\"\n\u{e9}")
    );
    assert_eq!(value_of(r#""42""#), string("42"));
}

#[test]
fn a_single_quoted_value_is_a_yaml_single_quoted_string() {
    assert_eq!(value_of("'it''s: here'"), string("it's: here"));
}

#[test]
fn a_value_that_starts_with_a_bracket_or_brace_is_a_collection() {
    let Value::Array(items) = value_of(r#"["a", 1, null]"#) else {
        panic!("not an array");
    };
    assert_eq!(items.len(), 3);
    let Value::Object(object) = value_of(r#"{"b":1,"a":[]}"#) else {
        panic!("not an object");
    };
    assert_eq!(object.get("a"), Some(&Value::Array(vec![])));
}

#[test]
fn a_space_and_hash_start_a_comment_after_a_plain_value() {
    assert_eq!(value_of("HIGH # urgent"), string("HIGH"));
    assert_eq!(value_of("C#"), string("C#"));
}

#[test]
fn a_comment_may_follow_a_quoted_value() {
    assert_eq!(value_of(r#""a # b" # note"#), string("a # b"));
    assert_eq!(value_of("'a # b' # note"), string("a # b"));
}
