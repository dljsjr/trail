use trail_jcs::Value;
use trail_page::{ConflictBlock, Error, NoteLabel, PagePlacement, ProjectPage, TaskPage};
use trail_payload::{FieldName, RelationType};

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

fn task() -> TaskPage {
    TaskPage {
        title: text("Import progress indicator"),
        project: "APP".to_owned(),
        kind: "TASK".to_owned(),
        parent: None,
        fields: vec![],
        created_at_ms: NOVEMBER_27,
        updated_at_ms: NOVEMBER_28_NOON,
        relations: vec![],
        body: String::new(),
        conflicts: vec![],
    }
}

#[test]
fn a_field_conflict_renders_in_field_order_even_if_the_projected_value_is_absent() {
    let page = TaskPage {
        fields: vec![
            (field("status"), text("DONE")),
            (field("assignee"), text("Someone")),
        ],
        conflicts: vec![ConflictBlock::Field {
            name: field("priority"),
            base: text("MEDIUM"),
            sides: vec![text("HIGH"), Value::Null],
        }],
        ..task()
    };
    assert!(page.render().unwrap().contains(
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
fn a_diff3_body_block_replaces_the_body_and_writes_empty_and_trailing_lines() {
    let page = TaskPage {
        body: "Projected body, not written".to_owned(),
        conflicts: vec![ConflictBlock::Body {
            base: String::new(),
            sides: vec!["First\n".to_owned(), "Second".to_owned()],
        }],
        ..task()
    };
    assert!(page.render().unwrap().ends_with(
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
fn three_sides_render_as_a_snapshot_with_the_base_after_the_first_side() {
    let page = TaskPage {
        conflicts: vec![ConflictBlock::Body {
            base: "---\n".to_owned(),
            sides: vec![
                "<<<<<<<<< looks like a marker".to_owned(),
                String::new(),
                "Last".to_owned(),
            ],
        }],
        ..task()
    };
    assert!(page.render().unwrap().ends_with(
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
fn a_note_goes_after_the_times_and_before_relation_lists() {
    let id = "0123456789abcdefghjkmnpqrstvwxyz0123456789abcdefghjg";
    let page = TaskPage {
        relations: vec![(relation("related"), vec!["APP-abcd".to_owned()])],
        conflicts: vec![ConflictBlock::Note {
            label: NoteLabel::Kind {
                kind: "upcoming".parse().unwrap(),
                id: id.parse().unwrap(),
            },
            text: "======= ordinary text".to_owned(),
        }],
        ..task()
    };
    let text = page.render().unwrap();
    assert!(text.contains(&format!(
        "\
updated_at: 2026-11-28T12:00:00.000Z
<<<<<<<< conflict note upcoming {id}
======= ordinary text
>>>>>>>> conflict note upcoming {id} ends
related:
"
    )));
}

#[test]
fn a_placement_block_replaces_project_kind_and_parent_with_one_block() {
    let placement = |project: &str, kind: &str, parent: Option<&str>| PagePlacement {
        project: project.to_owned(),
        kind: kind.to_owned(),
        parent: parent.map(str::to_owned),
    };
    let page = TaskPage {
        project: "LIVE".to_owned(),
        kind: "SUBTASK".to_owned(),
        parent: Some("LIVE-0123".to_owned()),
        fields: vec![(field("status"), text("IN PROGRESS"))],
        conflicts: vec![ConflictBlock::Placement {
            base: placement("APP", "TASK", None),
            sides: vec![
                placement("APP", "BUG", None),
                placement("WEB", "SUBTASK", Some("WEB-0000")),
            ],
        }],
        ..task()
    };
    assert!(page.render().unwrap().starts_with(
        "\
---
title: Import progress indicator
<<<<<<< conflict placement: side 1 of 2
project: APP
kind: BUG
||||||| base
project: APP
kind: TASK
=======
project: WEB
kind: SUBTASK
parent: WEB-0000
>>>>>>> conflict placement: side 2 of 2
status: IN PROGRESS
"
    ));
}

#[test]
fn a_task_renders_as_the_page_of_the_spec_example() {
    let page = TaskPage {
        fields: vec![
            (field("status"), text("IN PROGRESS")),
            (field("reporter"), text("Doug Stephen")),
            (field("priority"), text("MEDIUM")),
            (field("assignee"), text("Doug Stephen")),
        ],
        relations: vec![(relation("depends_on"), vec!["APP-7hd2".to_owned()])],
        body: "Show progress while large files import. See APP-q8w5 for the parser.".to_owned(),
        ..task()
    };

    assert_eq!(
        page.render().unwrap(),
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
    let page = TaskPage {
        kind: "SUBTASK".to_owned(),
        parent: Some("APP-k3x9".to_owned()),
        ..task()
    };

    assert!(
        page.render()
            .unwrap()
            .contains("kind: SUBTASK\nparent: APP-k3x9\ncreated_at")
    );
}

#[test]
fn relations_are_sorted_by_type_and_peer_and_empty_ones_are_left_out() {
    let page = TaskPage {
        relations: vec![
            (
                relation("related"),
                vec!["APP-b".to_owned(), "APP-a".to_owned()],
            ),
            (relation("blocked_by"), vec![]),
            (relation("depends_on"), vec!["APP-z".to_owned()]),
        ],
        ..task()
    };

    assert!(
        page.render()
            .unwrap()
            .ends_with("depends_on:\n  - APP-z\nrelated:\n  - APP-a\n  - APP-b\n---\n")
    );
}

#[test]
fn a_task_without_a_body_has_no_body_part() {
    assert!(task().render().unwrap().ends_with("Z\n---\n"));
}

#[test]
fn the_renderer_adds_one_line_feed_after_the_body() {
    let page = TaskPage {
        body: "a\n\nb\n".to_owned(),
        ..task()
    };

    assert!(page.render().unwrap().ends_with("Z\n---\n\na\n\nb\n\n"));
}

#[test]
fn times_are_written_in_utc_to_the_millisecond() {
    let times = |created_at_ms| {
        let page = TaskPage {
            created_at_ms,
            ..task()
        };
        page.render()
            .unwrap()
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
fn a_project_renders_conflicted_fields_before_the_times_and_rule_notes_after() {
    let id = "0123456789abcdefghjkmnpqrstvwxyz0123456789abcdefghjg";
    let page = ProjectPage {
        fields: vec![
            (field("key"), text("APP")),
            (field("name"), text("Projected name")),
        ],
        created_at_ms: NOVEMBER_27,
        updated_at_ms: NOVEMBER_28_NOON,
        body: String::new(),
        conflicts: vec![
            ConflictBlock::Field {
                name: field("name"),
                base: text("Original name"),
                sides: vec![text("First name"), text("Second name")],
            },
            ConflictBlock::Note {
                label: NoteLabel::Rule {
                    name: "New rule\nsecond line".to_owned(),
                    id: id.parse().unwrap(),
                },
                text: "Note.".to_owned(),
            },
        ],
    };
    let text = page.render().unwrap();
    assert_eq!(
        text,
        format!(
            r#"---
key: APP
<<<<<<< conflict field name: side 1 of 2
name: First name
||||||| base
name: Original name
=======
name: Second name
>>>>>>> conflict field name: side 2 of 2
created_at: 2026-11-27T00:00:00.000Z
updated_at: 2026-11-28T12:00:00.000Z
<<<<<<< conflict rule "New rule\nsecond line" {id}
Note.
>>>>>>> conflict rule "New rule\nsecond line" {id} ends
---
"#
        )
    );
    let parsed = crate::parse(&text, &[]).unwrap();
    assert_eq!(parsed.blocks.len(), 2);
}

#[test]
fn a_project_renders_its_fields_sorted_then_its_times() {
    let page = ProjectPage {
        fields: vec![
            (field("name"), text("Application")),
            (field("key"), text("APP")),
            (field("status"), text("active")),
        ],
        created_at_ms: NOVEMBER_27,
        updated_at_ms: NOVEMBER_28_NOON,
        body: "About the app.".to_owned(),
        conflicts: vec![],
    };

    assert_eq!(
        page.render().unwrap(),
        "---
key: APP
name: Application
status: active
created_at: 2026-11-27T00:00:00.000Z
updated_at: 2026-11-28T12:00:00.000Z
---

About the app.
"
    );
}

#[test]
fn a_field_that_repeats_a_fixed_key_is_refused() {
    let page = TaskPage {
        fields: vec![(field("title"), text("again"))],
        ..task()
    };

    assert_eq!(page.render(), Err(Error::DuplicateKey("title".to_owned())));
}

#[test]
fn a_value_nested_too_deep_is_refused() {
    let deep =
        (0..trail_jcs::MAX_DEPTH + 1).fold(Value::Null, |inner, _| Value::Array(vec![inner]));
    let page = TaskPage {
        fields: vec![(field("deep"), deep)],
        ..task()
    };

    assert!(matches!(
        page.render(),
        Err(Error::UnwritableValue { key, .. }) if key == "deep"
    ));
}

fn field_line(value: Value) -> String {
    let page = TaskPage {
        fields: vec![(field("note"), value)],
        ..task()
    };
    page.render()
        .unwrap()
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
    assert_eq!(field_line(Value::Null), "null");
    assert_eq!(field_line(object), r#"{"a":"x","b":[1,null]}"#);
}

#[test]
fn a_title_that_is_not_a_string_is_shown_as_it_is() {
    let page = TaskPage {
        title: Value::Null,
        ..task()
    };

    assert!(page.render().unwrap().starts_with("---\ntitle: null\n"));
}
