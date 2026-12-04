use trail_id::EntityId;
use trail_jcs::Value;
use trail_payload::Placement;
use trail_schema::{Schema, UNASSIGNED};
use trail_task::{Draft, Error};

fn id(symbol: &str) -> EntityId {
    format!("{symbol:0<52}").parse().unwrap()
}

fn draft() -> Draft {
    Draft {
        title: "Title".parse().unwrap(),
        kind: None,
        priority: None,
        body: None,
    }
}

#[test]
fn creates_a_task_with_required_fields_and_default_placement() {
    let project = id("a");
    let reporter = id("b");
    let create = draft()
        .create(&Schema::format_1(), project, None, reporter)
        .unwrap();
    assert_eq!(
        create.fields,
        [
            ("title", "Title".to_owned()),
            ("status", "NOT STARTED".into()),
            ("priority", "MEDIUM".into()),
            ("reporter", reporter.to_string()),
            ("assignee", UNASSIGNED.to_string()),
        ]
        .map(|(field, text)| (field.parse().unwrap(), Value::String(text)))
        .into()
    );
    assert_eq!(
        create.placement,
        Some(Placement {
            project,
            kind: "TASK".into(),
            parent: None
        })
    );
}

#[test]
fn places_a_subtask_under_a_task_or_bug_in_the_same_project() {
    let project = id("a");
    let parent = id("b");
    let reporter = id("c");
    let schema = Schema::format_1();
    let placement = Placement {
        project,
        kind: "BUG".into(),
        parent: None,
    };

    let create = draft()
        .create(&schema, project, Some((parent, &placement)), reporter)
        .unwrap();
    assert_eq!(
        create.placement,
        Some(Placement {
            project,
            kind: "SUBTASK".into(),
            parent: Some(parent)
        })
    );
}

#[test]
fn refuses_subtasks_without_parents_and_top_level_kinds_with_parents() {
    let project = id("a");
    let parent = id("b");
    let reporter = id("c");
    let schema = Schema::format_1();
    let placement = Placement {
        project,
        kind: "TASK".into(),
        parent: None,
    };

    let subtask = Draft {
        kind: Some(schema.parse_task_kind("SUBTASK").unwrap()),
        ..draft()
    };
    assert_eq!(
        subtask.create(&schema, project, None, reporter),
        Err(Error::ParentRequired)
    );

    let task = Draft {
        kind: Some(schema.parse_task_kind("TASK").unwrap()),
        ..draft()
    };
    assert_eq!(
        task.create(&schema, project, Some((parent, &placement)), reporter),
        Err(Error::ParentForbidden)
    );
}

#[test]
fn refuses_a_parent_in_another_project_or_a_subtask_parent() {
    let project = id("a");
    let parent = id("b");
    let reporter = id("c");
    let schema = Schema::format_1();
    let other_project = Placement {
        project: id("d"),
        kind: "TASK".into(),
        parent: None,
    };
    let subtask = Placement {
        project,
        kind: "SUBTASK".into(),
        parent: Some(id("e")),
    };

    assert_eq!(
        draft().create(&schema, project, Some((parent, &other_project)), reporter),
        Err(Error::ParentProject)
    );
    assert_eq!(
        draft().create(&schema, project, Some((parent, &subtask)), reporter),
        Err(Error::ParentKind)
    );
}
