use trail_jcs::Value;
use trail_log::Sides;
use trail_payload::{FieldName, RelationType};
use trail_task_md::{
    BlockValues, Error, FieldLine, ParsedLocation, TaskFile, WrittenLocation, WrittenParent,
    WrittenValue,
};

use crate::{kind, shown, spelled};

fn field(name: &str) -> FieldName {
    name.parse().unwrap()
}

fn relation(name: &str) -> RelationType {
    name.parse().unwrap()
}

fn text(value: &str) -> Value {
    Value::String(value.to_owned())
}

const NOVEMBER_27: u64 = 1_795_737_600_000;
const NOVEMBER_28_NOON: u64 = 1_795_867_200_000;

fn task() -> TaskFile {
    TaskFile {
        location: WrittenLocation::Lines {
            project: Some(spelled("APP")),
            parent: None,
        },
        kind: kind("TASK"),
        fields: [(field("title"), shown(text("Import progress indicator")))].into(),
        created_at: NOVEMBER_27.try_into().unwrap(),
        updated_at: NOVEMBER_28_NOON.try_into().unwrap(),
        relations: Default::default(),
        body: String::new(),
        body_block: None,
        divergence: None,
    }
}

#[test]
fn a_field_conflict_is_written_in_field_order_even_if_the_projected_value_is_absent() {
    let file = TaskFile {
        fields: [
            (field("status"), shown(text("DONE"))),
            (field("assignee"), shown(text("Someone"))),
            (field("priority"), priority_block(None)),
        ]
        .into(),
        ..task()
    };
    assert!(file.render(&[]).unwrap().text.contains(
        "\
assignee: Someone
<<<<<<< conflict field priority: side 1 of 2
priority: HIGH
||||||| base
priority: MEDIUM
=======
>>>>>>> conflict field priority: side 2 of 2
status: DONE
"
    ));
}

#[test]
fn a_parent_conflict_is_written_in_place_of_both_location_lines() {
    let file = TaskFile {
        location: WrittenLocation::Block(BlockValues {
            base: WrittenParent::Project(spelled("APP")),
            sides: Sides {
                first: WrittenParent::Project(spelled("WEB")),
                second: WrittenParent::Task(spelled("APP-a")),
                rest: vec![],
            },
        }),
        ..task()
    };
    let rendered = file.render(&[]).unwrap();
    assert!(
        rendered.text.starts_with(
            "\
---
title: Import progress indicator
kind: TASK
<<<<<<< conflict parent: side 1 of 2
project: WEB
||||||| base
project: APP
=======
parent: APP-a
>>>>>>> conflict parent: side 2 of 2
"
        ),
        "{}",
        rendered.text
    );
    let parsed = crate::parse(&rendered.text).unwrap();
    assert!(matches!(parsed.location, ParsedLocation::Block(_)));
}

fn priority_block(second: Option<&str>) -> FieldLine<WrittenValue> {
    let value = |word| WrittenValue::Json(text(word));
    FieldLine::Block(BlockValues {
        base: Some(value("MEDIUM")),
        sides: Sides {
            first: Some(value("HIGH")),
            second: second.map(value),
            rest: vec![],
        },
    })
}

#[test]
fn generated_rule_notes_cannot_change_the_values_or_conflict_blocks() {
    let mut file = task();
    file.fields
        .insert(field("priority"), priority_block(Some("LOW")));
    let plain = file.render(&[]).unwrap().text;
    let annotated = file
        .render(&["Open subtask.\rtitle: New title\r\n---\n<<<<<<< marker".into()])
        .unwrap()
        .text;

    let last_marker = annotated.find(">>>>>>> conflict field priority").unwrap();
    let first_note = annotated.find("# Rule conflicts (generated):").unwrap();
    assert!(last_marker < first_note, "{annotated}");
    assert!(
        annotated.ends_with("# Open subtask.\n# title: New title\n# ---\n# <<<<<<< marker\n---\n")
    );
    let schema = trail_schema::Schema::format_1();
    assert_eq!(
        trail_task_md::parse_task(&annotated, &schema, None).unwrap(),
        trail_task_md::parse_task(&plain, &schema, None).unwrap(),
    );
}

#[test]
fn a_diff3_body_block_replaces_the_body_and_writes_empty_and_trailing_lines() {
    let file = TaskFile {
        body: "Projected body, not written".to_owned(),
        body_block: Some(BlockValues {
            base: String::new(),
            sides: Sides {
                first: "First\n".into(),
                second: "Second".into(),
                rest: vec![],
            },
        }),
        ..task()
    };
    assert!(file.render(&[]).unwrap().text.ends_with(
        "\
---\n\n<<<<<<< conflict body: side 1 of 2
First

||||||| base
=======
Second
>>>>>>> conflict body: side 2 of 2
"
    ));
}

#[test]
fn a_three_sided_block_has_the_base_after_the_first_side() {
    let file = TaskFile {
        body_block: Some(BlockValues {
            base: "---\n".to_owned(),
            sides: Sides {
                first: "<<<<<<<<< looks like a marker".into(),
                second: String::new(),
                rest: vec!["Last".into()],
            },
        }),
        ..task()
    };
    assert!(file.render(&[]).unwrap().text.ends_with(
        "\
---\n\n<<<<<<<<<< conflict body
++++++++++ side 1 of 3
<<<<<<<<< looks like a marker
---------- base
---

++++++++++ side 2 of 3
++++++++++ side 3 of 3
Last
>>>>>>>>>> conflict body ends
"
    ));
}

#[test]
fn a_task_file_holds_its_frontmatter_relations_and_body() {
    let file = TaskFile {
        fields: [
            (field("title"), shown(text("Import progress indicator"))),
            (field("status"), shown(text("IN PROGRESS"))),
            (field("reporter"), shown(text("Doug Stephen"))),
            (field("priority"), shown(text("MEDIUM"))),
            (field("assignee"), shown(text("Doug Stephen"))),
        ]
        .into(),
        relations: [(relation("depends_on"), vec![spelled("APP-7hd2")])].into(),
        body: "Show progress while large files import. See APP-q8w5 for the parser.".to_owned(),
        ..task()
    };

    assert_eq!(
        file.render(&[]).unwrap().text,
        "---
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
"
    );
}

#[test]
fn a_subtask_shows_its_parent_after_its_kind() {
    let file = TaskFile {
        kind: kind("SUBTASK"),
        location: WrittenLocation::Lines {
            project: Some(spelled("APP")),
            parent: Some(spelled("APP-k3x9")),
        },
        ..task()
    };

    assert!(
        file.render(&[])
            .unwrap()
            .text
            .contains("kind: SUBTASK\nparent: APP-k3x9\ncreated_at")
    );
}

#[test]
fn relations_are_sorted_by_type_with_peers_as_given_and_empty_ones_are_left_out() {
    let file = TaskFile {
        relations: [
            (
                relation("related"),
                vec![spelled("APP-b"), spelled("APP-a")],
            ),
            (relation("blocked_by"), vec![]),
            (relation("depends_on"), vec![spelled("APP-z")]),
        ]
        .into(),
        ..task()
    };

    assert!(
        file.render(&[])
            .unwrap()
            .text
            .ends_with("depends_on:\n  - APP-z\nrelated:\n  - APP-b\n  - APP-a\n---\n")
    );
}

#[test]
fn a_task_without_a_body_has_no_body_part() {
    assert!(task().render(&[]).unwrap().text.ends_with("Z\n---\n"));
}

#[test]
fn the_writer_adds_one_line_feed_after_the_body() {
    let file = TaskFile {
        body: "a\n\nb\n".to_owned(),
        ..task()
    };

    assert!(
        file.render(&[])
            .unwrap()
            .text
            .ends_with("Z\n---\n\na\n\nb\n\n")
    );
}

#[test]
fn written_plain_bodies_and_block_sides_read_the_same_line_endings() {
    let raw = "First\r\nSecond\r";
    let expected = "First\nSecond";
    assert_eq!(trail_task_md::written_body(raw), expected);
    assert_eq!(trail_task_md::written_body("Another\r\n"), "Another\n");
    let mut file = TaskFile {
        body: raw.into(),
        ..task()
    };
    let schema = trail_schema::Schema::format_1();
    let read = |file: &TaskFile| {
        let rendered = file.render(&[]).unwrap();
        trail_task_md::parse_task(&rendered.text, &schema, rendered.body_width)
            .unwrap()
            .body
    };
    assert_eq!(read(&file), trail_task_md::Body::Plain(expected.into()));

    file.body_block = Some(BlockValues {
        base: raw.into(),
        sides: Sides {
            first: raw.into(),
            second: "Another\r\n".into(),
            rest: vec![],
        },
    });
    assert_eq!(
        read(&file),
        trail_task_md::Body::Block(BlockValues {
            base: expected.into(),
            sides: Sides {
                first: expected.into(),
                second: "Another\n".into(),
                rest: vec![]
            },
        })
    );
}

#[test]
fn times_are_written_in_utc_to_the_millisecond() {
    let times = |millis: u64| {
        let file = TaskFile {
            created_at: millis.try_into().unwrap(),
            ..task()
        };
        file.render(&[])
            .unwrap()
            .text
            .lines()
            .find_map(|line| line.strip_prefix("created_at: ").map(str::to_owned))
            .unwrap()
    };

    assert_eq!(times(0), "1970-01-01T00:00:00.000Z");
    assert_eq!(times(1_709_164_800_123), "2024-02-29T00:00:00.123Z");
    assert_eq!(times(951_782_399_999), "2000-02-28T23:59:59.999Z");
    assert_eq!(times(4_102_444_799_000), "2099-12-31T23:59:59.000Z");
}

#[test]
fn a_value_nested_too_deep_is_refused() {
    let deep =
        (0..trail_jcs::MAX_DEPTH + 1).fold(Value::Null, |inner, _| Value::Array(vec![inner]));
    let file = TaskFile {
        fields: [(field("deep"), shown(deep))].into(),
        ..task()
    };

    assert!(matches!(
        file.render(&[]).map(|markdown| markdown.text),
        Err(Error::UnwritableValue { key, .. }) if key == "deep"
    ));
}

fn field_line(value: Value) -> String {
    let file = TaskFile {
        fields: [(field("note"), shown(value))].into(),
        ..task()
    };
    file.render(&[])
        .unwrap()
        .text
        .lines()
        .find_map(|line| line.strip_prefix("note: ").map(str::to_owned))
        .unwrap()
}

#[test]
fn a_string_is_plain_when_a_yaml_reader_would_read_it_as_that_string() {
    for plain in [
        "MEDIUM",
        "IN PROGRESS",
        "Doug Stephen",
        "Doug Stephen (k3x)",
        "APP-k3x9",
        "x@y.z",
        "a,b/c_d.e+f",
        "a:b",
        "2026-11-27T00:00:00.000Z",
        "0x",
        "1e",
        "7 days",
    ] {
        assert_eq!(field_line(text(plain)), plain);
    }
}

#[test]
fn a_string_is_quoted_when_plain_text_would_read_as_something_else() {
    for (quoted, expected) in [
        ("", r#""""#),
        (" a", r#"" a""#),
        ("a ", r#""a ""#),
        ("a:", r#""a:""#),
        ("a: b", r#""a: b""#),
        ("a #b", r##""a #b""##),
        ("true", r#""true""#),
        ("False", r#""False""#),
        ("null", r#""null""#),
        ("NULL", r#""NULL""#),
        ("42", r#""42""#),
        ("042", r#""042""#),
        ("1.5e3", r#""1.5e3""#),
        ("0x1F", r#""0x1F""#),
        ("0o17", r#""0o17""#),
        ("-1", r#""-1""#),
        ("[a]", r#""[a]""#),
        ("é", "\"é\""),
        ("a\nb", r#""a\nb""#),
        ("say \"hi\"", r#""say \"hi\"""#),
        ("a\\b", r#""a\\b""#),
        ("\u{1}", r#""\u0001""#),
    ] {
        assert_eq!(field_line(text(quoted)), expected, "{quoted:?}");
    }
}

#[test]
fn other_values_are_written_as_one_line_of_canonical_json() {
    let number = |n| Value::Number(trail_jcs::Number::new(n).unwrap());
    let object = Value::Object(
        trail_jcs::Object::new([
            ("b".to_owned(), Value::Array(vec![number(1.0), Value::Null])),
            ("a".to_owned(), text("x")),
        ])
        .unwrap(),
    );

    assert_eq!(field_line(number(42.0)), "42");
    assert_eq!(field_line(Value::Bool(true)), "true");
    assert_eq!(field_line(object), r#"{"a":"x","b":[1,null]}"#);
}

#[test]
fn a_part_without_a_value_has_no_line() {
    let text = task().render(&[]).unwrap().text;

    assert!(text.starts_with("---\ntitle: "), "{text}");
    assert!(!text.contains("note"), "{text}");
}
