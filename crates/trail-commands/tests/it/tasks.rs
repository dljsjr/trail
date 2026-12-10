use std::rc::Rc;
use trail_commands::{Assignee, Error, Session, TaskFilter};
use trail_keys::ProjectKey;
use trail_task::{Changes, Draft};
use trail_testkit::GixFixture;

use crate::{CloneConfig, project};

fn session(repo: &GixFixture) -> Session<CloneConfig> {
    let mut session = Session::init(
        repo.open(),
        CloneConfig::default(),
        Rc::new(()),
        crate::schema(),
        Box::new(()),
    )
    .unwrap();
    session.project_create(project("APP")).unwrap();
    session.project_create(project("BUG")).unwrap();
    session
}

fn draft(title: &str) -> Draft {
    Draft {
        title: title.parse().unwrap(),
        kind: None,
        priority: None,
        body: None,
    }
}

#[test]
fn creates_subtasks_and_shows_identity_and_parent_labels() {
    let repo = GixFixture::new();
    let mut session = session(&repo);
    let app: ProjectKey = "APP".parse().unwrap();
    let root = session
        .task_create(&app, None, draft("Parent"), Default::default())
        .unwrap();
    let parent = root.key.parse().unwrap();

    let child = session
        .task_create(&app, Some(&parent), draft("Child"), Default::default())
        .unwrap();

    assert_eq!(child.project.full(), "APP");
    assert_eq!(child.parent.as_ref().unwrap().full(), root.key);
    assert_eq!(child.kind.as_str(), "SUBTASK");
    assert_eq!(child.reporter.full(), "Trail User");
    assert_eq!(child.title.as_str(), "Child");
    assert_eq!(child.created_at, child.updated_at);
    assert_eq!(
        session
            .task_show(&child.key.parse().unwrap())
            .unwrap()
            .summary,
        child
    );
}

#[test]
fn refuses_unknown_projects_and_cross_project_parents() {
    let repo = GixFixture::new();
    let mut session = session(&repo);
    let app = "APP".parse().unwrap();
    let bug = "BUG".parse().unwrap();
    let root = session
        .task_create(&app, None, draft("Parent"), Default::default())
        .unwrap();

    assert!(matches!(
        session.task_create(
            &"MISSING".parse().unwrap(),
            None,
            draft("Missing"),
            Default::default()
        ),
        Err(Error::ProjectNotFound(_))
    ));
    assert!(matches!(
        session.task_create(
            &bug,
            Some(&root.key.parse().unwrap()),
            draft("Wrong project"),
            Default::default(),
        ),
        Err(Error::Task(trail_task::Error::ParentProject))
    ));
    assert_eq!(session.task_list(TaskFilter::default()).unwrap().len(), 1);
}

#[test]
fn updates_fields_and_body_and_runs_workflow() {
    let repo = GixFixture::new();
    let mut session = session(&repo);
    let initial = session
        .task_create(
            &"APP".parse().unwrap(),
            None,
            draft("Original"),
            Default::default(),
        )
        .unwrap();
    let reference = initial.key.parse().unwrap();

    let picked_up = session.task_pickup(&reference).unwrap();
    assert_eq!(picked_up.status.as_str(), "IN PROGRESS");
    assert_eq!(picked_up.assignee.id, initial.reporter.id);

    let changes = Changes {
        title: Some("Updated".parse().unwrap()),
        priority: Some(session.schema().parse_task_priority("high").unwrap()),
        assignee: Some(Assignee::Unassign),
        body: Some("one\ntwo\n".parse().unwrap()),
        ..Changes::default()
    };
    let edited = session
        .task_update(&reference, changes, Default::default())
        .unwrap();
    assert_eq!(edited.title.as_str(), "Updated");
    assert_eq!(edited.priority.as_str(), "HIGH");
    assert_eq!(edited.assignee.id, trail_schema::UNASSIGNED);
    assert_eq!(edited.body, "one\ntwo\n");
    assert_eq!(edited.created_at, initial.created_at);
    assert!(edited.updated_at >= edited.created_at);

    let resolution = session.schema().parse_task_resolution("wontfix").unwrap();
    let complete = session.task_complete(&reference, resolution).unwrap();
    assert_eq!(complete.status.as_str(), "COMPLETE");
    assert_eq!(complete.resolution.unwrap().as_str(), "WONTFIX");

    let reopened = session.task_reopen(&reference).unwrap();
    assert_eq!(reopened.status.as_str(), "IN PROGRESS");
    assert_eq!(reopened.resolution, None);
}

#[test]
fn filters_tasks_by_project_exact_status_and_resolved_parent() {
    let repo = GixFixture::new();
    let mut session = session(&repo);
    let app = "APP".parse().unwrap();
    let bug = "BUG".parse().unwrap();
    let root = session
        .task_create(&app, None, draft("Parent"), Default::default())
        .unwrap();
    let parent = root.key.parse().unwrap();
    let child = session
        .task_create(&app, Some(&parent), draft("Child"), Default::default())
        .unwrap();
    session
        .task_create(&bug, None, draft("Unrelated"), Default::default())
        .unwrap();
    session
        .task_create(
            &app,
            Some(&parent),
            draft("Waiting sibling"),
            Default::default(),
        )
        .unwrap();
    session.task_pickup(&child.key.parse().unwrap()).unwrap();

    let status = session.schema().parse_task_status("in_progress").unwrap();
    let rows = session
        .task_list(TaskFilter {
            project: Some(&app),
            parent: Some(&parent),
            status: Some(&status),
            ..TaskFilter::default()
        })
        .unwrap();
    assert_eq!(
        rows.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![child.id]
    );
    assert_eq!(
        session
            .task_list(TaskFilter {
                project: Some(&app),
                ..TaskFilter::default()
            })
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        session
            .task_list(TaskFilter {
                parent: Some(&parent),
                ..TaskFilter::default()
            })
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn identities_that_share_a_name_get_labels_that_tell_them_apart() {
    let repo = GixFixture::new();
    let mut first = Session::init(
        repo.open(),
        CloneConfig::default(),
        Rc::new(()),
        crate::schema(),
        Box::new(()),
    )
    .unwrap();
    let app: ProjectKey = "APP".parse().unwrap();
    first.project_create(project("APP")).unwrap();
    let by_first = first
        .task_create(&app, None, draft("First"), Default::default())
        .unwrap();
    let store = trail_store::Store::open(repo.open()).unwrap();
    let mut second = Session::open(store, CloneConfig::default(), Rc::new(()), crate::schema());
    let by_second = second
        .task_create(&app, None, draft("Second"), Default::default())
        .unwrap();

    let reference = by_first.key.parse().unwrap();
    let by_first = second.task_show(&reference).unwrap().summary;
    assert_eq!(second.task_show(&reference).unwrap().summary, by_first);
    assert_eq!(
        second
            .task_show(&by_second.key.parse().unwrap())
            .unwrap()
            .summary,
        by_second
    );

    let labels: Vec<_> = [by_first, by_second]
        .iter()
        .map(|task| task.reporter.clone())
        .collect();
    for label in &labels {
        let id = label.id.to_string();
        let name = label.full();
        let prefix = name
            .strip_prefix("Trail User (")
            .and_then(|rest| rest.strip_suffix(')'))
            .unwrap_or_else(|| panic!("{name}"));
        assert!(prefix.len() >= 4 && id.starts_with(prefix), "{name}");
    }
    assert_ne!(labels[0].full(), labels[1].full());
}
