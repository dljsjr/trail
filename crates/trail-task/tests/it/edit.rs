use trail_jcs::Value;
use trail_payload::Assignment;
use trail_schema::{Schema, TaskResolution, TaskStatus};
use trail_task::{Changes, Edit, Error, ResolutionChange, plan_resolution_change};

fn status(schema: &Schema, word: &str) -> TaskStatus {
    schema.parse_task_status(word).unwrap()
}

fn done(schema: &Schema) -> TaskResolution {
    schema.parse_task_resolution("done").unwrap()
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
    let current = status(&schema, "NOT STARTED");
    let resolution = schema.parse_task_resolution("wontfix").unwrap();
    let patch = Edit::Complete(resolution)
        .plan(&schema, &current, None)
        .unwrap();

    assert_eq!(
        patch,
        [set("resolution", "WONTFIX"), set("status", "COMPLETE")]
    );
}

#[test]
fn pickup_assigns_the_clone_identity_and_uses_an_open_status() {
    let schema = Schema::format_1();
    let current = status(&schema, "NOT STARTED");
    let author = format!("{:0<52}", "a12").parse().unwrap();
    let patch = Edit::Pickup(author).plan(&schema, &current, None).unwrap();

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
    let (current, resolution) = (status(&schema, "COMPLETE"), done(&schema));
    for (edit, expected) in [
        (Edit::Reopen, "IN PROGRESS"),
        (
            Edit::Update(Changes {
                status: Some(schema.parse_task_status("NEEDS REVIEW").unwrap()),
                ..Changes::default()
            }),
            "NEEDS REVIEW",
        ),
    ] {
        let patch = edit.plan(&schema, &current, Some(&resolution)).unwrap();
        assert_eq!(
            patch,
            [
                Assignment::UnsetField("resolution".parse().unwrap()),
                set("status", expected)
            ]
        );
    }
}

#[test]
fn close_by_update_keeps_a_valid_stored_resolution() {
    let schema = Schema::format_1();
    let (current, resolution) = (status(&schema, "COMPLETE"), done(&schema));
    let edit = Edit::Update(Changes {
        status: Some(schema.parse_task_status("COMPLETE").unwrap()),
        ..Changes::default()
    });

    let patch = edit.plan(&schema, &current, Some(&resolution)).unwrap();
    assert_eq!(patch, [set("status", "COMPLETE")]);
}

#[test]
fn an_ordinary_update_cannot_close_without_a_resolution() {
    let schema = Schema::format_1();
    let current = status(&schema, "NOT STARTED");
    let edit = Edit::Update(Changes {
        status: Some(schema.parse_task_status("COMPLETE").unwrap()),
        ..Changes::default()
    });
    assert_eq!(
        edit.plan(&schema, &current, None),
        Err(Error::ResolutionRequired)
    );
}

#[test]
fn an_explicit_clear_is_a_request_to_leave_no_resolution() {
    let schema = Schema::format_1();
    let closed = status(&schema, "COMPLETE");
    let open = status(&schema, "IN PROGRESS");
    let resolution = done(&schema);
    assert_eq!(
        plan_resolution_change(
            &schema,
            &closed,
            Some(&resolution),
            None,
            ResolutionChange::Clear
        ),
        Err(Error::ResolutionRequired),
    );
    assert_eq!(
        plan_resolution_change(
            &schema,
            &closed,
            Some(&resolution),
            Some(&open),
            ResolutionChange::Clear
        ),
        Ok(None),
    );
}
