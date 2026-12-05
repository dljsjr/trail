use proptest::prelude::*;
use trail_file_format::{BlockPart, BlockValue, ConflictBlock, ParsedBlock, ParsedFile, TaskFile};
use trail_jcs::{Number, Object, Value};
use trail_payload::{FieldName, RelationType};
use trail_schema::Schema;

use crate::{field as field_of, parse, peers as peers_of, string};

const AWKWARD: &[&str] = &[
    "",
    " ",
    "a ",
    " a",
    "a:",
    "a: b",
    "a #b",
    "a # b",
    "#",
    "-",
    "- a",
    "[a]",
    "{a}",
    "true",
    "True",
    "NULL",
    "null",
    "false",
    "42",
    "042",
    "0x1F",
    "0o17",
    "1e5",
    "1E+5",
    "1.",
    "1.5",
    ".5",
    "-1",
    "+1",
    "'",
    "\"",
    "\\",
    "a\nb",
    "a\tb",
    "a\rb",
    "\r\n",
    "\u{0}",
    "\u{7f}",
    "é",
    "日本",
    "😀",
    "\u{2028}",
    "\u{85}",
    "---",
    "<<<<<<< x",
    "a'b",
    "a\"b",
    "~",
    "yes",
    "key: value",
    "a,b",
    "a, b",
    "(x)",
    "x@y.z",
    "2026-11-27T00:00:00.000Z",
    "a::b",
    "a:b",
    "1e",
    "1e+",
    "0x",
    "e5",
    "5e",
    "TRUE",
    "fAlSe",
    "*a",
    "&a",
    "!a",
    "|",
    ">",
    "%a",
    "@a",
    "`a",
    "a\\nb",
    "\u{80}",
    "\u{9f}",
    "\u{feff}",
    "\u{fffe}",
    "\u{ffff}",
    "0b101",
    "0B101",
    "0X1F",
    "0O17",
    "inf",
    "nan",
    ".inf",
    "-.Inf",
    ".NaN",
    "1_000",
    "<<",
];

/// A task as a file may name it, a key of digits and letters that a YAML
/// reader might take for a number included.
fn reference() -> impl Strategy<Value = String> {
    "([A-Z]{2,4}-)?[0-9a-fbx]{1,6}"
}

/// Text that a YAML reader might take for a number.
fn number_like() -> impl Strategy<Value = String> {
    "[+-]?(0[bBoOxX])?[0-9a-fA-F_.:eE+-]{0,6}"
}

fn task_file_with(title: &str, field: Option<Value>, peers: Vec<String>) -> TaskFile {
    let mut fields = vec![(trail_schema::fields::TITLE, string(title))];
    fields.extend(field.map(|value| (trail_schema::fields::LEGACY_KEYS, value)));
    TaskFile {
        project: "APP".to_owned(),
        kind: "TASK".to_owned(),
        parent: None,
        fields,
        created_at: 0_u64.try_into().unwrap(),
        updated_at: 0_u64.try_into().unwrap(),
        relations: vec![("related".parse::<RelationType>().unwrap(), peers)],
        body: String::new(),
        conflicts: vec![],
        rule_notes: vec![],
    }
}

fn read_back(file: &TaskFile) -> ParsedFile {
    let text = file.write().unwrap();
    parse(&text).unwrap_or_else(|error| panic!("{error}\n{text}"))
}

#[test]
fn an_awkward_string_reads_back_unchanged_as_a_title_or_a_field() {
    for text in AWKWARD {
        let file = read_back(&task_file_with(text, Some(string(text)), vec![]));

        assert_eq!(
            field_of(&file, "title"),
            Some(&string(text)),
            "title {text:?}"
        );
        assert_eq!(
            field_of(&file, "legacy_keys"),
            Some(&string(text)),
            "field {text:?}"
        );
    }
}

#[test]
fn a_reference_that_reads_like_a_number_reads_back_as_a_reference() {
    for reference in ["42", "012", "1e5", "0b101", "0x1f"] {
        let file = read_back(&task_file_with(
            "t",
            Some(string("f")),
            vec![reference.to_owned()],
        ));

        assert_eq!(
            peers_of(&file, "related"),
            Some(vec![reference.to_owned()]),
            "{reference}"
        );
    }
}

#[test]
fn json_values_read_back_unchanged() {
    let number = |n| Value::Number(Number::new(n).unwrap());
    let object = Value::Object(
        Object::new([
            ("b".to_owned(), Value::Array(vec![number(1.5), Value::Null])),
            ("a".to_owned(), string("x: y # z")),
        ])
        .unwrap(),
    );
    for value in [
        number(0.0),
        number(-12.0),
        number(1e30),
        number(0.000001),
        Value::Bool(true),
        Value::Bool(false),
        Value::Array(vec![]),
        Value::Object(Object::new([]).unwrap()),
        object,
    ] {
        let file = read_back(&task_file_with("t", Some(value.clone()), vec![]));

        assert_eq!(field_of(&file, "legacy_keys"), Some(&value), "{value:?}");
    }
}

#[test]
fn writing_a_task_file_twice_produces_the_same_bytes() {
    let file = task_file_with("a", Some(string("b")), vec!["x".to_owned(), "y".to_owned()]);

    assert_eq!(file.write().unwrap(), file.write().unwrap());
}

fn value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<f64>()
            .prop_filter_map("finite", Number::new)
            .prop_map(Value::Number),
        any::<String>().prop_map(Value::String),
        "[ -~]{0,6}".prop_map(Value::String),
        number_like().prop_map(Value::String),
    ];
    leaf.prop_recursive(3, 24, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
            prop::collection::btree_map(any::<String>(), inner, 0..4)
                .prop_map(|members| Value::Object(Object::new(members).unwrap())),
        ]
    })
}

proptest! {
    #[test]
    fn generated_body_blocks_read_back_the_same_sides_with_longer_markers(
        prefixes in prop::collection::vec((0..=14usize, "[^\r\n]{0,8}"), 6),
        base_marker in 0..6usize,
        count in 2..=6usize,
        mut text in prop::collection::vec("[^\r]{0,24}", 6),
    ) {
        let markers = ['<', '|', '=', '>', '+', '-'];
        let (run, tail) = &prefixes[base_marker];
        let long_line = format!("{}{}", markers[base_marker].to_string().repeat(*run), tail);
        let base = format!("\n{long_line}\n");
        text.truncate(count);
        let mut file = task_file_with("Task", None, vec![]);
        file.conflicts.push(ConflictBlock::Body { base: base.clone(), sides: text.clone() });

        let bytes = file.write().unwrap();
        let read = trail_file_format::parse_task(&bytes, &Schema::format_1(), true).unwrap();
        prop_assert_eq!(&read.blocks[0], &ParsedBlock {
            part: BlockPart::Body,
            base: BlockValue::Body(base),
            sides: text.into_iter().map(BlockValue::Body).collect(),
        });
        let opening = bytes.split_once("\n---\n\n").unwrap().1;
        let width = opening.bytes().take_while(|&byte| byte == b'<').count();
        prop_assert!(width >= 7 && width > *run, "width {width} did not exceed the generated run of {run}");
    }

    #[test]
    fn any_task_file_reads_back_unchanged(
        title in prop_oneof![any::<String>(), number_like()],
        fields in prop::collection::btree_map(prop::sample::select(vec!["priority", "status", "legacy_keys", "reporter", "assignee", "resolution"]), value().prop_filter("a present field cannot be null", |v| v != &Value::Null), 0..5),
        peers in prop::collection::btree_set(reference(), 0..4),
        body in "[^\r]*",
    ) {
        let file = TaskFile {
            project: "APP".to_owned(),
            kind: "TASK".to_owned(),
            parent: Some("APP-k3x9".to_owned()),
            fields: [(trail_schema::fields::TITLE, string(&title))]
                .into_iter()
                .chain(fields.iter().map(|(k, v)| (k.parse::<FieldName>().unwrap(), v.clone())))
                .collect(),
            created_at: 1_u64.try_into().unwrap(),
            updated_at: 2_u64.try_into().unwrap(),
            relations: vec![("depends_on".parse::<RelationType>().unwrap(), peers.iter().cloned().collect())],
            body: body.clone(),
            conflicts: vec![],
            rule_notes: vec![],
        };

        let read = read_back(&file);

        prop_assert_eq!(&read.body, &body);
        prop_assert_eq!(field_of(&read, "title"), Some(&Value::String(title)));
        for (name, value) in &fields {
            prop_assert_eq!(field_of(&read, name), Some(value));
        }
        let written = (!peers.is_empty()).then(|| peers.into_iter().collect::<Vec<_>>());
        prop_assert_eq!(peers_of(&read, "depends_on"), written);
    }
}
