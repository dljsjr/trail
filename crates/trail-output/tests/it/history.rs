use serde_json::{Value, json};
use trail_commands::{
    Change, ConflictTarget, Content, Detail, Envelope, FieldValue, Label, Set, TargetPart,
};
use trail_id::OpId;
use trail_jcs::Value as Stored;
use trail_op::Source;
use trail_output::Format;
use trail_payload::ConflictKind;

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
        content: Content::Understood {
            envelope: Envelope {
                source,
                author,
                time: 1_796_000_000_123,
            },
            detail,
        },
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
            field("priority", FieldValue::Value(Stored::Null)),
            Set::Body(String::new()),
            Set::Relation {
                relation: "depends_on".parse().unwrap(),
                peer: task_label("APP-ef01"),
                held: true,
            },
            Set::Relation {
                relation: "related".parse().unwrap(),
                peer: task_label("APP-gh23"),
                held: false,
            },
            Set::Placement {
                project: user("APP"),
                kind: "TASK".into(),
                parent: None,
            },
        ]),
    )
}

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn changes_in_json_name_what_they_set_as_task_show_names_it() {
    let output = Format::Json.history(&[created(), hand_edit()]);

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
                "conflict": null,
                "resolves": [],
                "understood": true,
            },
            {
                "id": CHANGE_ID,
                "op": "remove_relation",
                "source": "manual_edit",
                "author": {"id": USER_ID, "name": "Test User"},
                "time": "2026-11-30T00:53:20.123Z",
                "set": {
                    "priority": null,
                    "body": "",
                    "depends_on": {"added": "APP-ef01"},
                    "related": {"removed": "APP-gh23"},
                    "project": "APP",
                    "kind": "TASK",
                    "parent": null,
                },
                "conflict": null,
                "resolves": [],
                "understood": true,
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
        Detail::Conflict {
            kind: ConflictKind::Rule {
                rule: "open_subtask_of_closed_parent".into(),
            },
            targets: vec![
                ConflictTarget {
                    task: task_label("APP-abcd"),
                    part: TargetPart::Placement,
                },
                ConflictTarget {
                    task: task_label("APP-ef01"),
                    part: TargetPart::Field("status".parse().unwrap()),
                },
                ConflictTarget {
                    task: task_label("APP-abcd"),
                    part: TargetPart::Relation {
                        relation: "related".parse().unwrap(),
                        peer: task_label("APP-gh23"),
                    },
                },
            ],
        },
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

fn newer_payload() -> Change {
    Change {
        content: Content::NewerPayload {
            envelope: Envelope {
                source: Source::Other("robot".into()),
                author: Some(user("Test User")),
                time: 1_796_000_000_123,
            },
        },
        ..change("set_field", Source::Command, None, Detail::Sets(vec![]))
    }
}

fn newer_envelope() -> Change {
    Change {
        content: Content::NewerEnvelope,
        ..change("teleport", Source::Command, None, Detail::Sets(vec![]))
    }
}

#[test]
fn a_merges_conflict_and_resolve_in_json_have_no_author() {
    let output = parse(&Format::Json.history(&[merge_conflict(), merge_resolve()]));

    assert_eq!(output[0]["source"], "merge");
    assert_eq!(output[0]["author"], json!(null));
    assert_eq!(output[0]["set"], json!({}));
    assert_eq!(
        output[0]["conflict"],
        json!({
            "kind": "rule",
            "rule": "open_subtask_of_closed_parent",
            "targets": [
                {"task": "APP-abcd", "part": "placement"},
                {"task": "APP-ef01", "part": "field:status"},
                {"task": "APP-abcd", "part": format!("relation:related:{TASK_ID}"), "peer": "APP-gh23"},
            ],
        })
    );
    assert_eq!(output[1]["set"], json!({"priority": "LOW"}));
    assert_eq!(output[1]["resolves"], json!([CHANGE_ID]));
}

#[test]
fn a_newer_trails_change_in_json_claims_nothing_it_cannot_read() {
    let output = parse(&Format::Json.history(&[newer_payload(), newer_envelope()]));

    assert_eq!(
        output,
        json!([
            {
                "id": CHANGE_ID,
                "op": "set_field",
                "source": "robot",
                "author": {"id": USER_ID, "name": "Test User"},
                "time": "2026-11-30T00:53:20.123Z",
                "set": null,
                "conflict": null,
                "resolves": [],
                "understood": false,
            },
            {
                "id": CHANGE_ID,
                "op": "teleport",
                "source": null,
                "author": null,
                "time": null,
                "set": null,
                "conflict": null,
                "resolves": [],
                "understood": false,
            },
        ])
    );
}

#[test]
fn changes_in_text_say_when_from_where_and_by_whom_then_what_they_set() {
    let output = Format::Text.history(&[created(), hand_edit()]);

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
  priority: (none)
  body: (none)
  Added depends_on APP-ef01
  Removed related APP-gh23
  project: APP
  kind: TASK
  parent: (none)"
        )
    );
}

#[test]
fn a_merge_in_text_names_the_conflict_and_counts_what_it_resolves() {
    let concurrent = change(
        "conflict",
        Source::Merge,
        None,
        Detail::Conflict {
            kind: ConflictKind::Concurrent { base: op_id() },
            targets: vec![ConflictTarget {
                task: task_label("APP-abcd"),
                part: TargetPart::Field("priority".parse().unwrap()),
            }],
        },
    );
    let both = Change {
        resolves: vec![op_id(), op_id()],
        ..merge_resolve()
    };

    let output = Format::Text.history(&[concurrent, merge_conflict(), merge_resolve(), both]);

    assert_eq!(
        output,
        "\
2026-11-30T00:53:20.123Z  merge
  Recorded a conflict: APP-abcd priority

2026-11-30T00:53:20.123Z  merge
  Recorded a conflict (rule open_subtask_of_closed_parent): APP-abcd placement, APP-ef01 status, APP-abcd related APP-gh23

2026-11-30T00:53:20.123Z  merge
  priority: LOW
  Resolved a conflict

2026-11-30T00:53:20.123Z  merge
  priority: LOW
  Resolved 2 conflicts"
    );
}

#[test]
fn a_newer_trails_change_in_text_says_so_and_still_says_what_it_resolves() {
    let closing = Change {
        resolves: vec![op_id()],
        ..newer_envelope()
    };

    let output = Format::Text.history(&[newer_payload(), closing]);

    assert_eq!(
        output,
        format!(
            "\
2026-11-30T00:53:20.123Z  robot  Test User ({USER_ID})
  A change from a newer version of Trail: set_field

A change from a newer version of Trail: teleport
  Resolved a conflict"
        )
    );
}
