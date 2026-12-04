use trail_file_format::Entry;
use trail_jcs::Value;

use crate::{parse, relation_types};

fn string(text: &str) -> Entry {
    Entry::Value(Value::String(text.to_owned()))
}

// Storage spec appendix A.4.
const SPEC_FILE: &str = "---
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
fn the_spec_example_file_reads_as_its_entries_and_body() {
    let file = parse(SPEC_FILE, &relation_types()).unwrap();

    let entries: Vec<_> = file
        .frontmatter
        .iter()
        .map(|(key, entry)| (key.as_str(), entry.clone()))
        .collect();
    assert_eq!(
        entries,
        [
            ("title", string("Import progress indicator")),
            ("project", string("APP")),
            ("kind", string("TASK")),
            ("assignee", string("Doug Stephen")),
            ("priority", string("MEDIUM")),
            ("reporter", string("Doug Stephen")),
            ("status", string("IN PROGRESS")),
            ("created_at", string("2026-11-27T00:00:00.000Z")),
            ("updated_at", string("2026-11-28T12:00:00.000Z")),
            ("depends_on", Entry::List(vec!["APP-7hd2".to_owned()])),
        ]
    );
    assert_eq!(
        file.body,
        "Show progress while large files import. See APP-q8w5 for the parser."
    );
}

fn value_of(line: &str) -> Entry {
    let file = parse(
        &format!("---\nlegacy_key: {line}\n---\n"),
        &relation_types(),
    )
    .unwrap();
    file.frontmatter.get("legacy_key").unwrap().clone()
}

fn number(n: f64) -> Entry {
    Entry::Value(Value::Number(trail_jcs::Number::new(n).unwrap()))
}

#[test]
fn a_plain_json_number_is_a_number() {
    assert_eq!(value_of("42"), number(42.0));
    assert_eq!(value_of("-1.5e3"), number(-1500.0));
}

#[test]
fn a_plain_true_or_false_is_a_boolean() {
    assert_eq!(value_of("true"), Entry::Value(Value::Bool(true)));
    assert_eq!(value_of("false"), Entry::Value(Value::Bool(false)));
}

#[test]
fn a_plain_null_is_null() {
    assert_eq!(value_of("null"), Entry::Value(Value::Null));
}

#[test]
fn other_plain_text_that_looks_like_a_number_is_a_string() {
    assert_eq!(value_of("01"), string("01"));
    assert_eq!(value_of("0x1F"), string("0x1F"));
    assert_eq!(value_of("True"), string("True"));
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
fn a_value_that_starts_with_a_bracket_or_brace_is_json() {
    let Entry::Value(Value::Array(items)) = value_of(r#"["a", 1, null]"#) else {
        panic!("not an array");
    };
    assert_eq!(items.len(), 3);
    let Entry::Value(Value::Object(object)) = value_of(r#"{"b":1,"a":[]}"#) else {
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
