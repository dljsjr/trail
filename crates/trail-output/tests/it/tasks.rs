use serde_json::{Value, json};
use trail_jcs::Value as Stored;
use trail_log::Sides;
use trail_output::Format;
use trail_schema::Schema;
use trail_views::{ConflictSides, ConflictView, FieldValue, Label};

use crate::{TASK_ID, USER_ID, task, task_view};

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn a_task_in_json_has_one_member_per_fact() {
    let output = Format::Json.task(&task(), &Schema::format_1()).unwrap();

    assert_eq!(
        parse(&output),
        json!({
            "key": "APP-abcd",
            "id": TASK_ID,
            "title": "First task",
            "status": "IN PROGRESS",
            "priority": "LOW",
            "kind": "TASK",
            "project": "APP",
            "assignee": {"id": USER_ID, "name": "Test User"},
            "reporter": {"id": USER_ID},
            "blocked_by": [],
            "depends_on": [],
            "related": [],
            "body": "Body text\nsecond line\n",
            "created_at": "2026-11-30T00:53:20.123Z",
            "updated_at": "2026-11-30T00:54:20.000Z",
        })
    );
    assert!(!output.contains('\n'));
}

#[test]
fn a_task_shown_in_json_has_its_empty_collections_and_empty_body() {
    let mut task = task_view();
    task.summary.body = String::new();

    let output = parse(&Format::Json.task_show(&task, &Schema::format_1()).unwrap());

    for key in ["blocked_by", "depends_on", "related", "conflicts"] {
        assert_eq!(output[key], json!([]), "{key}");
    }
    assert_eq!(output["body"], json!(""));
    assert_eq!(output.get("parent"), None);
    assert_eq!(output.get("resolution"), None);
}

fn task_with_relations() -> trail_views::TaskView {
    let peer = |name: Option<&str>| Label {
        id: crate::id(USER_ID),
        name: name.map(str::to_owned),
    };
    let mut task = task_view();
    task.summary.relations = [
        (
            "blocked_by".parse().unwrap(),
            vec![peer(Some("APP-ef01")), peer(Some("OPS-ef01"))],
        ),
        ("related".parse().unwrap(), vec![peer(None)]),
    ]
    .into();
    task
}

#[test]
fn a_task_in_json_lists_the_keys_of_its_peers_by_relation_type() {
    let output = parse(
        &Format::Json
            .task_show(&task_with_relations(), &Schema::format_1())
            .unwrap(),
    );

    assert_eq!(output["blocked_by"], json!(["APP-ef01", "OPS-ef01"]));
    assert_eq!(output["depends_on"], json!([]));
    assert_eq!(output["related"], json!([USER_ID]));
}

#[test]
fn a_task_in_text_has_a_line_for_each_relation_type_with_peers() {
    let mut task = task_with_relations();
    task.summary.parent = Some(Label {
        id: crate::id(USER_ID),
        name: Some("APP-0001".into()),
    });

    let output = Format::Text.task_show(&task, &Schema::format_1()).unwrap();

    assert!(
        output.contains(&format!(
            "\
Parent:     APP-0001
Blocked by: APP-ef01, OPS-ef01
Related:    {USER_ID}
Assignee:"
        )),
        "{output}"
    );
    assert!(!output.contains("Depends on"), "{output}");
}

#[test]
fn a_task_in_text_lists_its_facts_then_the_body() {
    let output = Format::Text.task(&task(), &Schema::format_1()).unwrap();

    assert_eq!(
        output,
        format!(
            "\
APP-abcd: First task
Status:     IN PROGRESS
Priority:   LOW
Kind:       TASK
Project:    APP
Assignee:   Test User
Reporter:   {USER_ID}
Created:    2026-11-30T00:53:20.123Z
Updated:    2026-11-30T00:54:20.000Z

Body text
second line"
        )
    );
}

#[test]
fn a_task_in_text_names_its_parent_and_resolution() {
    let mut task = task();
    task.body = String::new();
    task.parent = Some(trail_views::Label {
        id: crate::id(USER_ID),
        name: Some("APP-ef01".into()),
    });
    task.resolution = Some(Schema::format_1().parse_task_resolution("wontfix").unwrap());

    let output = Format::Text.task(&task, &Schema::format_1()).unwrap();

    assert!(output.contains("\nParent:     APP-ef01\n"), "{output}");
    assert!(output.contains("\nResolution: WONTFIX\n"), "{output}");
    assert!(output.ends_with("Z"), "{output}");
}

#[test]
fn a_task_list_in_json_is_an_array_of_task_objects() {
    let mut second = task();
    second.key = "APP-ef01".into();

    let output = parse(
        &Format::Json
            .tasks(&[task(), second], &Schema::format_1())
            .unwrap(),
    );

    assert_eq!(output.as_array().unwrap().len(), 2);
    assert_eq!(output[0]["key"], json!("APP-abcd"));
    assert_eq!(output[1]["key"], json!("APP-ef01"));
    assert_eq!(
        parse(&Format::Json.tasks(&[], &Schema::format_1()).unwrap()),
        json!([])
    );
}

#[test]
fn a_task_list_in_text_aligns_one_row_per_task() {
    let mut bug = task();
    bug.key = "APP-ef01".into();
    let schema = Schema::format_1();
    bug.kind = schema.parse_task_kind("bug").unwrap();
    bug.status = schema.parse_task_status("not started").unwrap();
    bug.priority = schema.parse_task_priority("high").unwrap();
    bug.title = "A bug".parse().unwrap();

    let output = Format::Text
        .tasks(&[task(), bug], &Schema::format_1())
        .unwrap();

    assert_eq!(
        output,
        "\
APP-abcd  TASK  IN PROGRESS  LOW   First task
APP-ef01  BUG   NOT STARTED  HIGH  A bug"
    );
    assert_eq!(
        Format::Text.tasks(&[], &Schema::format_1()).unwrap(),
        "No tasks found."
    );
}

fn task_with_conflicts() -> trail_views::TaskView {
    let id = |digit: char| format!("{digit:0<52}").parse().unwrap();
    let value = |text: &str| Some(FieldValue::Value(Stored::String(text.into())));
    let mut task = task_view();
    task.conflicts = vec![
        ConflictView::Field {
            name: "priority".parse().unwrap(),
            values: ConflictSides {
                ids: vec![id('a')],
                base: None,
                sides: Sides {
                    first: None,
                    second: value("LOW"),
                    rest: vec![],
                },
            },
        },
        ConflictView::Field {
            name: "assignee".parse().unwrap(),
            values: ConflictSides {
                ids: vec![id('b'), id('c')],
                base: value("x"),
                sides: Sides {
                    first: None,
                    second: Some(FieldValue::Identity(Label {
                        id: crate::id(USER_ID),
                        name: None,
                    })),
                    rest: vec![],
                },
            },
        },
        ConflictView::Body(ConflictSides {
            ids: vec![id('d')],
            base: "Base".into(),
            sides: Sides {
                first: String::new(),
                second: "Theirs".into(),
                rest: vec![],
            },
        }),
    ];
    task
}

#[test]
fn a_task_in_json_shows_each_open_conflict_with_its_sides() {
    let output = parse(
        &Format::Json
            .task_show(&task_with_conflicts(), &Schema::format_1())
            .unwrap(),
    );

    let id = |digit: char| format!("{digit:0<52}");
    assert_eq!(
        output["conflicts"],
        json!([
            {
                "kind": "concurrent",
                "part": "field:priority",
                "ids": [id('a')],
                "sides": [{}, {"value": "LOW"}],
            },
            {
                "kind": "concurrent",
                "part": "field:assignee",
                "ids": [id('b'), id('c')],
                "base": "x",
                "sides": [{}, {"value": {"id": USER_ID}}],
            },
            {
                "kind": "concurrent",
                "part": "body",
                "ids": [id('d')],
                "base": "Base",
                "sides": [{"value": ""}, {"value": "Theirs"}],
            },
        ])
    );
}
