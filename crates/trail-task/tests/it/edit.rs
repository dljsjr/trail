use std::collections::BTreeMap;

use trail_jcs::Value;
use trail_payload::{Assignment, FieldName};
use trail_schema::Schema;
use trail_task::{Changes, Edit, Error};

fn fields(values: &[(&str, &str)]) -> BTreeMap<FieldName, Value> {
    values
        .iter()
        .map(|(field, value)| (field.parse().unwrap(), Value::String((*value).into())))
        .collect()
}

fn set(field: &str, value: &str) -> Assignment {
    Assignment::Field {
        field: field.parse().unwrap(),
        value: Value::String(value.into()),
    }
}

#[test]
fn complete_sets_status_and_resolution_together() {
    let schema = Schema::format_1();
    let current = fields(&[("status", "NOT STARTED")]);
    let resolution = schema.parse_task_resolution("wontfix").unwrap();
    let patch = Edit::Complete(resolution).plan(&schema, &current).unwrap();

    assert_eq!(
        patch,
        [set("resolution", "WONTFIX"), set("status", "COMPLETE")]
    );
}

#[test]
fn pickup_assigns_the_clone_identity_and_uses_an_open_status() {
    let schema = Schema::format_1();
    let current = fields(&[("status", "NOT STARTED")]);
    let author = format!("{:0<52}", "a12").parse().unwrap();
    let patch = Edit::Pickup(author).plan(&schema, &current).unwrap();

    assert_eq!(
        patch,
        [
            set("status", "IN PROGRESS"),
            set("assignee", &author.to_string())
        ]
    );
}

#[test]
fn reopening_or_changing_to_an_open_status_clears_resolution() {
    let schema = Schema::format_1();
    let current = fields(&[("status", "COMPLETE"), ("resolution", "DONE")]);
    for (edit, status) in [
        (Edit::Reopen, "IN PROGRESS"),
        (
            Edit::Update(Changes {
                status: Some(schema.parse_task_status("NEEDS REVIEW").unwrap()),
                ..Changes::default()
            }),
            "NEEDS REVIEW",
        ),
    ] {
        let patch = edit.plan(&schema, &current).unwrap();
        assert_eq!(
            patch,
            [
                Assignment::UnsetField("resolution".parse().unwrap()),
                set("status", status)
            ]
        );
    }
}

#[test]
fn close_by_update_keeps_a_valid_stored_resolution() {
    let schema = Schema::format_1();
    let current = fields(&[("status", "COMPLETE"), ("resolution", "DONE")]);
    let edit = Edit::Update(Changes {
        status: Some(schema.parse_task_status("COMPLETE").unwrap()),
        ..Changes::default()
    });

    let patch = edit.plan(&schema, &current).unwrap();
    assert_eq!(patch, [set("status", "COMPLETE")]);
}

#[test]
fn close_by_update_refuses_an_unknown_stored_resolution() {
    let schema = Schema::format_1();
    let current = fields(&[("status", "COMPLETE"), ("resolution", "CANCELLED")]);
    let edit = Edit::Update(Changes {
        status: Some(schema.parse_task_status("COMPLETE").unwrap()),
        ..Changes::default()
    });

    assert_eq!(edit.plan(&schema, &current), Err(Error::ResolutionRequired));
}

#[test]
fn an_ordinary_update_cannot_close_without_a_resolution() {
    let schema = Schema::format_1();
    let current = fields(&[("status", "NOT STARTED")]);
    let edit = Edit::Update(Changes {
        status: Some(schema.parse_task_status("COMPLETE").unwrap()),
        ..Changes::default()
    });
    assert_eq!(edit.plan(&schema, &current), Err(Error::ResolutionRequired));
}
