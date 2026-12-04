use std::fs;

use trail_backend_gix::{CommitMeta, Git};
use trail_commands::Error;
use trail_commands_git::GitSession;
use trail_files::TaskDirectory;
use trail_fsync::Durability;
use trail_id::EntityId;
use trail_jcs::Value;
use trail_op::{CanonicalObject, EntityType, OpKind};
use trail_payload::encode_set_field;
use trail_schema::fields::{self, Form};
use trail_store::{NewOperation, NewOrigin, Store};
use trail_task::Draft;
use trail_testkit::Fixture;

fn draft(title: &str) -> Draft {
    Draft {
        title: title.parse().unwrap(),
        kind: None,
        priority: None,
        body: None,
    }
}

fn app_project() -> trail_project::Draft {
    trail_project::Draft::new("APP".parse().unwrap(), "App".parse().unwrap(), None, None)
}

fn session(fixture: &Fixture, root: &std::path::Path) -> GitSession<TaskDirectory> {
    fixture.git(root, &["config", "--local", "user.name", "Test User"]);
    fixture.git(
        root,
        &["config", "--local", "user.email", "test@example.com"],
    );
    let checked = trail_repository::open(root).unwrap();
    let task_files = TaskDirectory::for_working_tree(&checked);
    trail_commands_git::init(
        checked,
        Default::default(),
        task_files,
        std::rc::Rc::new(()),
        std::sync::Arc::new(trail_schema::Schema::format_1()),
    )
    .unwrap()
}

#[test]
fn a_session_rejects_a_bad_edit_and_then_works_again() {
    let fixture = Fixture::new();
    let root = fixture.git_repo("repo");
    let mut session = session(&fixture, &root);
    let app = "APP".parse().unwrap();
    session.project_create(app_project()).unwrap();
    let task = session.task_create(&app, None, draft("First")).unwrap();
    let path = root.join(format!(".trail/tasks/APP/{}.md", task.key));
    assert!(fs::read_to_string(&path).unwrap().contains("title: First"));
    assert!(root.join(".trail/tasks/APP/PROJECT.md").exists());

    fs::write(&path, "hand edit\n").unwrap();

    let rejected = session
        .task_create(&app, None, draft("Second"))
        .unwrap_err();
    let Error::Rejected { edits, .. } = rejected else {
        panic!("expected a rejected edit, not {rejected}");
    };
    assert_eq!(fs::read_to_string(&edits[0].saved).unwrap(), "hand edit\n");
    assert!(fs::read_to_string(&path).unwrap().contains("title: First"));
    session.task_create(&app, None, draft("Second")).unwrap();
}

#[test]
fn every_field_of_a_task_and_of_a_project_shows_in_its_file() {
    let fixture = Fixture::new();
    let root = fixture.git_repo("repo");
    let mut session = session(&fixture, &root);
    let app = "APP".parse().unwrap();
    let project = session.project_create(app_project()).unwrap();
    let task = session.task_create(&app, None, draft("First")).unwrap();
    let identity = task.reporter.id;
    let value = |form| match form {
        Form::Title | Form::Text | Form::Line => Value::String("Words".into()),
        Form::ProjectKey => Value::String("APP".into()),
        Form::IdentityId | Form::ReporterId => Value::String(identity.to_string()),
        Form::Aliases => Value::Array(vec![]),
        Form::TaskStatus => Value::String("COMPLETE".into()),
        Form::TaskPriority => Value::String("HIGH".into()),
        Form::TaskResolution => Value::String("DONE".into()),
        Form::ProjectStatus => Value::String("paused".into()),
    };
    for (ty, entity) in [
        (EntityType::Task, task.id),
        (EntityType::Project, project.id),
    ] {
        append(
            &root,
            ty,
            entity,
            fields::forms(ty)
                .map(|(field, form)| {
                    let payload = encode_set_field(field.clone(), value(form)).unwrap();
                    (OpKind::SetField, payload)
                })
                .collect(),
            identity,
        );
    }

    session.task_create(&app, None, draft("Second")).unwrap();

    let task_file = root.join(format!(".trail/tasks/APP/{}.md", task.key));
    let project_file = root.join(".trail/tasks/APP/PROJECT.md");
    for (ty, path) in [
        (EntityType::Task, task_file),
        (EntityType::Project, project_file),
    ] {
        let text = fs::read_to_string(path).unwrap();
        for (field, _) in fields::forms(ty) {
            assert!(
                text.lines()
                    .any(|line| line.starts_with(&format!("{field}: "))),
                "`{field}` is missing from:\n{text}"
            );
        }
    }
}

/// Appends changes to the history of `entity` with the store's own writer.
fn append(
    root: &std::path::Path,
    ty: EntityType,
    entity: EntityId,
    changes: Vec<(OpKind, CanonicalObject)>,
    author: EntityId,
) {
    let checked = trail_repository::open(root).unwrap();
    let store = Store::open(Git::open(&checked, Durability::Off).unwrap()).unwrap();
    let lock = store.lock(|_| {}).unwrap();
    let mut txn = lock.txn(ty).unwrap();
    let operations = changes
        .into_iter()
        .map(|(kind, payload)| NewOperation {
            kind,
            payload,
            origin: NewOrigin::Command(author),
            ts: 1_u64.try_into().unwrap(),
            resolves: Default::default(),
        })
        .collect();
    txn.append(Some(entity), operations).unwrap();
    let meta = CommitMeta {
        name: "Test User",
        email: "test@example.com",
        seconds: 0,
        message: "Append test changes",
    };
    txn.commit(&meta, &mut ()).unwrap();
}
