use serde_json::{Value, json};
use trail_commands::{ConflictSides, ConflictView, FieldValue, Label, RelationView};
use trail_jcs::Value as Stored;
use trail_output::Format;
use trail_schema::Schema;

use crate::{TASK_ID, USER_ID, task};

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
fn a_task_in_json_shows_values_of_another_type_as_stored() {
    let mut task = task();
    task.fields
        .insert("priority".parse().unwrap(), Stored::Bool(true));
    task.fields.insert(
        "resolution".parse().unwrap(),
        Stored::Array(vec![Stored::Null]),
    );
    task.assignee = None;
    task.parent = Some(trail_commands::Label {
        id: crate::id(USER_ID),
        name: Some("APP-ef01".into()),
    });

    let output = parse(&Format::Json.task(&task, &Schema::format_1()).unwrap());

    assert_eq!(output["priority"], json!(true));
    assert_eq!(output["resolution"], json!([null]));
    assert_eq!(output.get("assignee"), None);
    assert_eq!(output["parent"], json!("APP-ef01"));
}

#[test]
fn a_task_in_json_leaves_out_each_single_value_that_it_doesnt_have() {
    let mut task = task();
    task.project = None;
    task.kind = None;
    task.assignee = None;
    task.reporter = None;
    task.created_at = None;
    task.updated_at = None;
    task.fields = [("resolution".parse().unwrap(), Stored::Null)].into();
    task.body = String::new();

    assert_eq!(
        parse(&Format::Json.task_show(&task, &Schema::format_1()).unwrap()),
        json!({
            "key": "APP-abcd",
            "id": TASK_ID,
            "body": "",
            "blocked_by": [],
            "depends_on": [],
            "related": [],
            "conflicts": [],
        })
    );
}

/// Peers in the order the store gives them, which isn't the order of their keys.
fn task_with_relations() -> trail_commands::TaskView {
    let link = |relation: &str, name: Option<&str>| RelationView {
        relation: relation.parse().unwrap(),
        peer: Label {
            id: crate::id(USER_ID),
            name: name.map(str::to_owned),
        },
    };
    let mut task = task();
    task.relations = vec![
        link("blocked_by", Some("OPS-ef01")),
        link("blocked_by", Some("APP-ef01")),
        link("related", None),
    ];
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
    task.parent = Some(Label {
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
Assignee:   Test User ({USER_ID})
Reporter:   {USER_ID}
Created:    2026-11-30T00:53:20.123Z
Updated:    2026-11-30T00:54:20.000Z

Body text
second line"
        )
    );
}

#[test]
fn a_task_in_text_names_its_parent_and_resolution_and_omits_unset_facts() {
    let mut task = task();
    task.assignee = None;
    task.body = String::new();
    task.parent = Some(trail_commands::Label {
        id: crate::id(USER_ID),
        name: Some("APP-ef01".into()),
    });
    task.fields.insert(
        "resolution".parse().unwrap(),
        Stored::String("WONTFIX".into()),
    );

    let output = Format::Text.task(&task, &Schema::format_1()).unwrap();

    assert!(output.contains("\nParent:     APP-ef01\n"), "{output}");
    assert!(output.contains("\nResolution: WONTFIX\n"), "{output}");
    assert!(!output.contains("Assignee"), "{output}");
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
    bug.kind = Some("BUG".into());
    bug.fields.insert(
        "status".parse().unwrap(),
        Stored::String("NOT STARTED".into()),
    );
    bug.fields
        .insert("priority".parse().unwrap(), Stored::String("HIGH".into()));
    bug.fields
        .insert("title".parse().unwrap(), Stored::String("A bug".into()));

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

fn task_with_conflicts() -> trail_commands::TaskView {
    let id = |digit: char| format!("{digit:0<52}").parse().unwrap();
    let value = |text: &str| FieldValue::Value(Stored::String(text.into()));
    let mut task = task();
    task.conflicts = vec![
        ConflictView::Field {
            name: "priority".parse().unwrap(),
            values: ConflictSides {
                ids: vec![id('a')],
                base: FieldValue::Value(Stored::Null),
                sides: vec![value("LOW"), FieldValue::Value(Stored::Null)],
            },
        },
        ConflictView::Field {
            name: "assignee".parse().unwrap(),
            values: ConflictSides {
                ids: vec![id('b'), id('c')],
                base: value("x"),
                sides: vec![FieldValue::Identity(Label {
                    id: crate::id(USER_ID),
                    name: None,
                })],
            },
        },
        ConflictView::Body(ConflictSides {
            ids: vec![id('d')],
            base: "Base".into(),
            sides: vec![String::new(), "Theirs".into()],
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
                "sides": [{"value": "LOW"}, {}],
            },
            {
                "kind": "concurrent",
                "part": "field:assignee",
                "ids": [id('b'), id('c')],
                "base": "x",
                "sides": [{"value": {"id": USER_ID}}],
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
