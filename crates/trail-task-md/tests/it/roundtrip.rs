use hegel::{Generator, Phase, PrintableGenerator, TestCase, generators as gs};
use trail_jcs::{Number, Object, Value};
use trail_log::Sides;
use trail_payload::{FieldName, RelationType};
use trail_schema::Schema;
use trail_task_md::{BlockValues, Body, Error, ParsedFile, TaskFile, ValueError};

use crate::{field as field_of, kind, parse, peers as peers_of, shown, spelled, string};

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
fn reference() -> impl PrintableGenerator<String> {
    gs::from_regex("([A-Z]{2,4}-)?[0-9a-fbx]{1,6}")
}

/// Text that a YAML reader might take for a number.
fn number_like() -> impl PrintableGenerator<String> {
    gs::from_regex("[+-]?(0[bBoOxX])?[0-9a-fA-F_.:eE+-]{0,6}")
}

fn task_file_with(title: &str, field: Option<Value>, peers: Vec<String>) -> TaskFile {
    let mut fields = [(trail_schema::fields::TITLE, shown(string(title)))]
        .into_iter()
        .collect::<std::collections::BTreeMap<_, _>>();
    fields.extend(field.map(|value| (trail_schema::fields::LEGACY_KEYS, shown(value))));
    TaskFile {
        location: trail_task_md::WrittenLocation::Lines {
            project: Some(spelled("APP")),
            parent: None,
        },
        kind: kind("TASK"),
        fields,
        created_at: 0_u64.try_into().unwrap(),
        updated_at: 0_u64.try_into().unwrap(),
        relations: [(
            "related".parse::<RelationType>().unwrap(),
            peers.into_iter().map(spelled).collect(),
        )]
        .into(),
        body: String::new(),
        body_block: None,
        divergence: None,
    }
}

fn read_back(file: &TaskFile) -> ParsedFile {
    let text = file.render(&[]).unwrap().text;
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

    assert_eq!(
        file.render(&[]).unwrap().text,
        file.render(&[]).unwrap().text
    );
}

fn text() -> impl PrintableGenerator<String> {
    gs::text().exclude_categories(&["C"]).max_size(32)
}

fn value() -> impl PrintableGenerator<Value> {
    let leaf = hegel::one_of!(
        gs::just(Value::Null),
        gs::booleans().map(Value::Bool),
        gs::floats::<f64>()
            .allow_nan(false)
            .allow_infinity(false)
            .map(|n| Value::Number(Number::new(n).unwrap())),
        text().map(Value::String),
        gs::text()
            .min_codepoint(32)
            .max_codepoint(126)
            .max_size(6)
            .map(Value::String),
        number_like().map(Value::String),
    );
    gs::recursive(leaf, |inner| {
        hegel::one_of!(
            gs::vecs(inner.clone()).max_size(3).map(Value::Array),
            gs::btree_maps(text(), inner)
                .max_size(3)
                .map(|members| Value::Object(Object::from(members))),
        )
    })
    .max_depth(3)
    .max_leaves(3usize.pow(3))
}

#[hegel::test]
fn generated_body_blocks_read_back_the_same_sides_with_longer_markers(tc: TestCase) {
    let prefixes: [_; 6] = tc.draw(gs::arrays(hegel::tuples!(
        gs::integers::<usize>().max_value(14),
        gs::text().exclude_characters("\r\n").max_size(8)
    )));
    let base_marker = tc.draw(gs::integers::<usize>().max_value(5));
    let count = tc.draw(gs::integers::<usize>().min_value(2).max_value(6));
    let mut text: Vec<_> = tc.draw(
        gs::vecs(gs::text().exclude_characters("\r").max_size(24))
            .min_size(6)
            .max_size(6),
    );
    let markers = ['<', '|', '=', '>', '+', '-'];
    let (run, tail) = &prefixes[base_marker];
    let long_line = format!("{}{}", markers[base_marker].to_string().repeat(*run), tail);
    let base = format!("\n{long_line}\n");
    text.truncate(count);
    let mut file = task_file_with("Task", None, vec![]);
    let mut sides = text.into_iter();
    let block = BlockValues {
        base,
        sides: Sides {
            first: sides.next().unwrap(),
            second: sides.next().unwrap(),
            rest: sides.collect(),
        },
    };
    file.body_block = Some(block.clone());

    let rendered = file.render(&[]).unwrap();
    let read = trail_task_md::parse_task(&rendered.text, &Schema::format_1(), rendered.body_width)
        .unwrap();
    assert_eq!(read.body, Body::Block(block));
    let opening = rendered.text.split_once("\n---\n\n").unwrap().1;
    let width = opening.bytes().take_while(|&byte| byte == b'<').count();
    assert_eq!(rendered.body_width, Some(width));
    assert!(
        width >= 7 && width > *run,
        "width {width} did not exceed the generated run of {run}"
    );
}

#[hegel::test(phases = [Phase::Explicit])]
#[hegel::explicit_test_case(peers = vec![String::from("a"), String::new()])]
#[hegel::explicit_test_case(peers = vec![String::from("0 ")])]
fn invalid_peer_spellings_are_preserved_in_yaml_and_refused_as_references(tc: TestCase) {
    let peers = tc.draw(gs::vecs(gs::text()));
    let mut file = task_file_with("", None, vec![]);
    file.relations = [(
        "depends_on".parse().unwrap(),
        peers.iter().cloned().map(spelled).collect(),
    )]
    .into();
    let bytes = file.render(&[]).unwrap().text;
    let yaml = bytes
        .strip_prefix("---\n")
        .unwrap()
        .strip_suffix("---\n")
        .unwrap();
    let entries = trail_yaml::read_mapping(yaml).unwrap();
    let list = entries
        .iter()
        .find(|entry| entry.key == "depends_on")
        .unwrap();

    assert_eq!(
        list.value,
        Value::Array(peers.iter().cloned().map(Value::String).collect())
    );
    assert!(matches!(
        parse(&bytes),
        Err(Error::InvalidValue {
            key,
            source: ValueError::TaskReference { reference, .. },
            ..
        }) if key == "depends_on" && Some(&reference) == peers.last()
    ));
}

#[hegel::test]
fn any_task_file_reads_back_unchanged(tc: TestCase) {
    let title = tc.draw(hegel::one_of!(text(), number_like()));
    let fields = tc.draw(
        gs::btree_maps(
            gs::sampled_from(
                &[
                    "priority",
                    "status",
                    "legacy_keys",
                    "reporter",
                    "assignee",
                    "resolution",
                ][..],
            ),
            value().filter(|v| v != &Value::Null),
        )
        .max_size(4),
    );
    let peers = tc.draw(gs::btree_sets(reference()).max_size(3));
    let body = tc.draw(gs::text().exclude_characters("\r").max_size(32));
    let file = TaskFile {
        location: trail_task_md::WrittenLocation::Lines {
            project: Some(spelled("APP")),
            parent: Some(spelled("APP-k3x9")),
        },
        kind: kind("TASK"),
        fields: [(trail_schema::fields::TITLE, shown(string(&title)))]
            .into_iter()
            .chain(
                fields
                    .iter()
                    .map(|(k, v)| (k.parse::<FieldName>().unwrap(), shown(v.clone()))),
            )
            .collect(),
        created_at: 1_u64.try_into().unwrap(),
        updated_at: 2_u64.try_into().unwrap(),
        relations: [(
            "depends_on".parse::<RelationType>().unwrap(),
            peers.iter().cloned().map(spelled).collect(),
        )]
        .into(),
        body: body.clone(),
        body_block: None,
        divergence: None,
    };

    let read = read_back(&file);

    assert_eq!(read.body, Body::Plain(body));
    assert_eq!(field_of(&read, "title"), Some(&Value::String(title)));
    for (name, value) in &fields {
        assert_eq!(field_of(&read, name), Some(value));
    }
    let written = (!peers.is_empty()).then(|| peers.into_iter().collect::<Vec<_>>());
    assert_eq!(peers_of(&read, "depends_on"), written);
}
