use serde_json::{Value, json};
use trail_commands::{Change, ConflictTarget, Detail, Envelope, Set};
use trail_id::OpId;
use trail_jcs::Value as Stored;
use trail_op::Source;
use trail_output::Format;
use trail_payload::ConflictPart;
use trail_views::{FieldValue, Label};

use crate::{TASK_ID, USER_ID, id};

const CHANGE_ID: &str = "abcdefghjkmnpqrstvwxyz0123456789abcdefghjkmnpqrstvw0";

fn op_id() -> OpId {
    CHANGE_ID.parse().unwrap()
}

fn user(name: &str) -> Label {
    Label {
        id: id(USER_ID),
        name: Some(name.into()),
    }
}

fn task_label(key: &str) -> Label {
    Label {
        id: id(TASK_ID),
        name: Some(key.into()),
    }
}

fn change(op: &str, source: Source, author: Option<Label>, detail: Detail) -> Change {
    Change {
        id: op_id(),
        op: op.into(),
        resolves: vec![],
        envelope: Envelope {
            source,
            author,
            time: 1_796_000_000_123_u64.try_into().unwrap(),
        },
        detail,
    }
}

fn field(name: &str, value: FieldValue) -> Set {
    Set::Field {
        name: name.parse().unwrap(),
        value,
    }
}

fn text_value(value: &str) -> FieldValue {
    FieldValue::Value(Stored::String(value.into()))
}

fn created() -> Change {
    change(
        "create",
        Source::Command,
        Some(user("Test User")),
        Detail::Created(vec![
            Set::Placement {
                project: user("APP"),
                kind: "SUBTASK".into(),
                parent: Some(task_label("APP-ef01")),
            },
            field("reporter", FieldValue::Identity(user("Test User"))),
            field("title", text_value("First task")),
            Set::Body("Line one\nLine two".into()),
        ]),
    )
}

fn hand_edit() -> Change {
    change(
        "remove_relation",
        Source::ManualEdit,
        Some(user("Test User")),
        Detail::Sets(vec![
            Set::UnsetField("resolution".parse().unwrap()),
            Set::Body(String::new()),
            Set::Relation {
                relation: "depends_on".parse().unwrap(),
                peer: task_label("APP-ef01"),
                present: true,
            },
            Set::Relation {
                relation: "related".parse().unwrap(),
                peer: task_label("APP-gh23"),
                present: false,
            },
        ]),
    )
}

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn changes_in_json_name_what_they_set_as_task_show_names_it() {
    let output = Format::Json.history(&[created(), hand_edit()]).unwrap();

    assert_eq!(
        parse(&output),
        json!([
            {
                "id": CHANGE_ID,
                "op": "create",
                "source": "command",
                "author": {"id": USER_ID, "name": "Test User"},
                "time": "2026-11-30T00:53:20.123Z",
                "set": {
                    "project": "APP",
                    "kind": "SUBTASK",
                    "parent": "APP-ef01",
                    "reporter": {"id": USER_ID, "name": "Test User"},
                    "title": "First task",
                    "body": "Line one\nLine two",
                },
                "unset": [],
                "resolves": [],
            },
            {
                "id": CHANGE_ID,
                "op": "remove_relation",
                "source": "manual_edit",
                "author": {"id": USER_ID, "name": "Test User"},
                "time": "2026-11-30T00:53:20.123Z",
                "set": {
                    "body": "",
                    "depends_on": {"added": "APP-ef01"},
                    "related": {"removed": "APP-gh23"},
                },
                "unset": ["resolution"],
                "resolves": [],
            },
        ])
    );
    assert!(!output.contains('\n'));
}

fn merge_conflict() -> Change {
    change(
        "conflict",
        Source::Merge,
        None,
        Detail::Conflict(ConflictTarget {
            task: task_label("APP-abcd"),
            part: ConflictPart::Field("priority".parse().unwrap()),
        }),
    )
}

fn merge_resolve() -> Change {
    Change {
        resolves: vec![op_id()],
        ..change(
            "resolve",
            Source::Merge,
            None,
            Detail::Sets(vec![field("priority", text_value("LOW"))]),
        )
    }
}

#[test]
fn a_merges_conflict_and_resolve_in_json_have_no_author() {
    let output = parse(
        &Format::Json
            .history(&[merge_conflict(), merge_resolve()])
            .unwrap(),
    );

    assert_eq!(output[0]["source"], "merge");
    assert_eq!(output[0].get("author"), None);
    assert_eq!(output[1].get("author"), None);
    assert_eq!(output[1].get("conflict"), None);
    assert_eq!(output[0]["set"], json!({}));
    assert_eq!(
        output[0]["conflict"],
        json!({
            "kind": "concurrent",
            "targets": [{"task": "APP-abcd", "part": "field:priority"}],
        })
    );
    assert_eq!(output[1]["set"], json!({"priority": "LOW"}));
    assert_eq!(output[1]["resolves"], json!([CHANGE_ID]));
}

#[test]
fn changes_in_text_say_when_from_where_and_by_whom_then_what_they_set() {
    let output = Format::Text.history(&[created(), hand_edit()]).unwrap();

    assert_eq!(
        output,
        format!(
            "\
2026-11-30T00:53:20.123Z  command  Test User ({USER_ID})
  Created the task
  project: APP
  kind: SUBTASK
  parent: APP-ef01
  reporter: Test User ({USER_ID})
  title: First task
  body:
    Line one
    Line two

2026-11-30T00:53:20.123Z  manual_edit  Test User ({USER_ID})
  resolution: (none)
  body: (none)
  Added depends_on APP-ef01
  Removed related APP-gh23"
        )
    );
}

#[test]
fn a_merge_in_text_names_the_conflict_and_counts_what_it_resolves() {
    let both = Change {
        resolves: vec![op_id(), op_id()],
        ..merge_resolve()
    };

    let output = Format::Text
        .history(&[merge_conflict(), merge_resolve(), both])
        .unwrap();

    assert_eq!(
        output,
        "\
2026-11-30T00:53:20.123Z  merge
  Recorded a conflict: APP-abcd priority

2026-11-30T00:53:20.123Z  merge
  priority: LOW
  Resolved a conflict

2026-11-30T00:53:20.123Z  merge
  priority: LOW
  Resolved 2 conflicts"
    );
}

#[test]
fn a_creation_in_json_has_no_parent_key_for_a_task_without_a_parent() {
    let placed = change(
        "create",
        Source::Command,
        Some(user("Test User")),
        Detail::Created(vec![Set::Placement {
            project: user("APP"),
            kind: "TASK".into(),
            parent: None,
        }]),
    );

    let output = parse(&Format::Json.history(&[placed]).unwrap());

    assert_eq!(output[0]["set"], json!({"project": "APP", "kind": "TASK"}));
}
