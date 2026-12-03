use serde_json::{Value, json};
use trail_commands::{Label, RelationView};
use trail_jcs::Value as Stored;
use trail_output::Format;

use crate::{TASK_ID, USER_ID, task};

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn a_task_in_json_has_one_member_per_fact() {
    let output = Format::Json.task(&task());

    assert_eq!(
        parse(&output),
        json!({
            "key": "APP-abcd",
            "id": TASK_ID,
            "title": "First task",
            "status": "IN PROGRESS",
            "priority": "LOW",
            "resolution": null,
            "kind": "TASK",
            "project": "APP",
            "parent": null,
            "assignee": {"id": USER_ID, "name": "Test User"},
            "reporter": {"id": USER_ID, "name": null},
            "blocked_by": [],
            "depends_on": [],
            "related": [],
            "body": "Body text\nsecond line\n",
            "created_at": "2026-11-30T00:53:20.123Z",
            "updated_at": "2026-11-30T00:54:20.000Z",
            "holds_newer_data": false,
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

    let output = parse(&Format::Json.task(&task));

    assert_eq!(output["priority"], json!(true));
    assert_eq!(output["resolution"], json!([null]));
    assert_eq!(output["assignee"], json!(null));
    assert_eq!(output["parent"], json!("APP-ef01"));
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
    let output = parse(&Format::Json.task_show(&task_with_relations()));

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

    let output = Format::Text.task_show(&task);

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
fn a_task_with_newer_data_is_marked_in_show_and_list() {
    let mut task = task();
    task.holds_newer_data = true;

    let text = Format::Text.task(&task);
    let text_list = Format::Text.tasks(std::slice::from_ref(&task));
    assert_eq!(
        text.lines().next().unwrap(),
        "APP-abcd: First task [has changes from a newer version of Trail]"
    );
    assert!(
        text_list.ends_with("First task [has changes from a newer version of Trail]"),
        "{text_list}"
    );
    assert_eq!(
        parse(&Format::Json.task(&task))["holds_newer_data"],
        json!(true)
    );
    assert_eq!(
        parse(&Format::Json.tasks(&[task]))[0]["holds_newer_data"],
        json!(true)
    );
}

#[test]
fn a_task_in_text_lists_its_facts_then_the_body() {
    let output = Format::Text.task(&task());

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

    let output = Format::Text.task(&task);

    assert!(output.contains("\nParent:     APP-ef01\n"), "{output}");
    assert!(output.contains("\nResolution: WONTFIX\n"), "{output}");
    assert!(!output.contains("Assignee"), "{output}");
    assert!(output.ends_with("Z"), "{output}");
}

#[test]
fn a_task_list_in_json_is_an_array_of_task_objects() {
    let mut second = task();
    second.key = "APP-ef01".into();

    let output = parse(&Format::Json.tasks(&[task(), second]));

    assert_eq!(output.as_array().unwrap().len(), 2);
    assert_eq!(output[0]["key"], json!("APP-abcd"));
    assert_eq!(output[1]["key"], json!("APP-ef01"));
    assert_eq!(parse(&Format::Json.tasks(&[])), json!([]));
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

    let output = Format::Text.tasks(&[task(), bug]);

    assert_eq!(
        output,
        "\
APP-abcd  TASK  IN PROGRESS  LOW   First task
APP-ef01  BUG   NOT STARTED  HIGH  A bug"
    );
    assert_eq!(Format::Text.tasks(&[]), "No tasks found.");
}
