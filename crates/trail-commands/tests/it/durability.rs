use std::{cell::RefCell, io, rc::Rc};

use trail_commands::{Error, IdentityConfig, Session};
use trail_id::EntityId;
use trail_identity::Identity;
use trail_op::EntityType;
use trail_store::Store;
use trail_task::Draft;
use trail_testkit::GixFixture;

use crate::{BoxError, CloneConfig, project};

struct RecordingConfig<'a> {
    repo: &'a GixFixture,
    saved: Rc<RefCell<Vec<EntityId>>>,
    fail: bool,
}

impl IdentityConfig for RecordingConfig<'_> {
    fn identity(&self) -> Result<Option<EntityId>, BoxError> {
        Ok(self.saved.borrow().last().copied())
    }

    fn user(&self) -> Result<Identity, BoxError> {
        CloneConfig::default().user()
    }

    fn set_identity(&self, id: EntityId) -> Result<(), BoxError> {
        assert_eq!(logs(self.repo, EntityType::Project), 1);
        let records = Store::open(self.repo.open())
            .unwrap()
            .snapshot()
            .unwrap()
            .logs(EntityType::Identity)
            .unwrap();
        let [entity] = records.as_slice() else {
            panic!("expected one committed identity");
        };
        assert_eq!(entity.entity(), id);
        let operation = entity.records().first().operation();
        assert_eq!(operation.origin().author(), None);

        if self.fail {
            return Err(io::Error::other("fixture config write failed").into());
        }
        self.saved.borrow_mut().push(id);
        Ok(())
    }
}

#[test]
fn commits_identity_before_setting_config_and_reuses_it_on_the_next_write() {
    let repo = GixFixture::new();
    let saved = Rc::new(RefCell::new(Vec::new()));
    let config = RecordingConfig {
        repo: &repo,
        saved: saved.clone(),
        fail: false,
    };
    let mut session = Session::init(repo.open(), config, Rc::new(()), crate::schema()).unwrap();
    assert_eq!(logs(&repo, EntityType::Identity), 0);

    let project_id = session.project_create(project("APP")).unwrap().id;
    let identity = saved.borrow()[0];
    session.project_create(project("DOCS")).unwrap();

    assert_eq!(*saved.borrow(), vec![identity]);
    assert_eq!(logs(&repo, EntityType::Identity), 1);
    let store = Store::open(repo.open()).unwrap();
    let projects = store.snapshot().unwrap();
    let first = projects
        .logs(EntityType::Project)
        .unwrap()
        .into_iter()
        .find(|log| log.entity() == project_id)
        .unwrap();
    let operation = first.records().first().operation();
    assert_eq!(operation.origin().author(), Some(identity));
}

#[test]
fn project_write_uses_the_pinned_cache_and_publishes_its_checked_projection() {
    let repo = GixFixture::new();
    let schema = crate::schema();
    let mut session = Session::init(
        repo.open(),
        CloneConfig::default(),
        Rc::new(()),
        schema.clone(),
    )
    .unwrap();
    let old = session.project_create(project("OLD")).unwrap();
    let store = Store::open(repo.open()).unwrap();
    let lock = store.lock(|_| {}).unwrap();
    trail_cache::Cache::refresh(&lock, &schema, [], |_| {}).unwrap();
    drop(lock);
    hide_log_part(&repo, &store, EntityType::Project, old.id);

    let created = session.project_create(project("APP")).unwrap();

    let head = store.head().unwrap();
    let refreshed = trail_cache::Cache::open(&head, &schema).expect("write warmed its cache");
    assert!(refreshed.contains(EntityType::Project, old.id));
    assert!(refreshed.contains(EntityType::Project, created.id));
}

#[test]
fn a_warm_task_write_updates_its_cache_without_replaying_unrelated_tasks() {
    let repo = GixFixture::new();
    let schema = crate::schema();
    let mut session = Session::init(
        repo.open(),
        CloneConfig::default(),
        Rc::new(()),
        schema.clone(),
    )
    .unwrap();
    session.project_create(project("APP")).unwrap();
    let mut create = |title: &str| {
        session
            .task_create(
                &"APP".parse().unwrap(),
                None,
                Draft {
                    title: title.parse().unwrap(),
                    kind: None,
                    priority: None,
                    body: Some("Original body".parse().unwrap()),
                },
                Default::default(),
            )
            .unwrap()
    };
    let selected = create("Before");
    let untouched = create("Untouched");
    let store = Store::open(repo.open()).unwrap();
    let lock = store.lock(|_| {}).unwrap();
    trail_cache::Cache::refresh(&lock, &schema, [], |_| {}).unwrap();
    drop(lock);
    hide_log_part(&repo, &store, EntityType::Task, untouched.id);
    let before = store.tip().unwrap();
    let unchanged = session
        .task_update(
            &selected.key.parse().unwrap(),
            Default::default(),
            trail_commands::TaskRelations {
                related: Some(Vec::new()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(unchanged, selected);
    assert_eq!(store.tip().unwrap(), before);

    let result = session
        .task_update(
            &selected.key.parse().unwrap(),
            trail_task::Changes {
                title: Some("Edited".parse().unwrap()),
                ..Default::default()
            },
            Default::default(),
        )
        .unwrap();

    assert_eq!(result.title.as_str(), "Edited");
    let head = store.head().unwrap();
    let refreshed = trail_cache::Cache::open(&head, &schema).expect("write warmed its cache");
    assert!(refreshed.contains(EntityType::Task, untouched.id));
    let row = refreshed.row(selected.id).unwrap().unwrap();
    let trail_cache::RowData::Task(task) = row.data else {
        panic!("expected task row");
    };
    assert_eq!(task.title, result.title);
}

fn hide_log_part(repo: &GixFixture, store: &Store, kind: EntityType, id: EntityId) {
    let location = store
        .head()
        .unwrap()
        .log_location(kind, id)
        .unwrap()
        .unwrap();
    let backend = repo.open();
    let part = backend
        .tree(location.object_id())
        .unwrap()
        .into_iter()
        .next()
        .unwrap()
        .id
        .to_string();
    let (prefix, suffix) = part.split_at(2);
    std::fs::remove_file(repo.path().join("objects").join(prefix).join(suffix)).unwrap();
}

#[test]
fn a_config_write_failure_leaves_the_project_and_its_author_committed() {
    let repo = GixFixture::new();
    let saved = Rc::new(RefCell::new(Vec::new()));
    let config = RecordingConfig {
        repo: &repo,
        saved: saved.clone(),
        fail: true,
    };
    let mut session = Session::init(repo.open(), config, Rc::new(()), crate::schema()).unwrap();

    let error = session.project_create(project("APP")).unwrap_err();

    assert!(matches!(error, Error::SaveIdentity(_)));
    assert_eq!(logs(&repo, EntityType::Identity), 1);
    assert_eq!(logs(&repo, EntityType::Project), 1);
    assert!(saved.borrow().is_empty());
}

#[test]
fn completing_a_task_publishes_both_fields_in_one_commit() {
    let repo = GixFixture::new();
    let mut session = Session::init(
        repo.open(),
        CloneConfig::default(),
        Rc::new(()),
        crate::schema(),
    )
    .unwrap();
    session.project_create(project("APP")).unwrap();
    let task = session
        .task_create(
            &"APP".parse().unwrap(),
            None,
            Draft {
                title: "Task".parse().unwrap(),
                kind: None,
                priority: None,
                body: None,
            },
            Default::default(),
        )
        .unwrap();
    let before = repo.open().tip().unwrap().unwrap();
    let resolution = session.schema().parse_task_resolution("WONTFIX").unwrap();

    session
        .task_complete(&task.id.to_string().parse().unwrap(), resolution)
        .unwrap();

    let after = repo.open().tip().unwrap().unwrap();
    assert_eq!(repo.open().commit(after).unwrap().parents, vec![before]);
    let store = Store::open(repo.open()).unwrap();
    let (_, records) = store
        .snapshot()
        .unwrap()
        .logs(EntityType::Task)
        .unwrap()
        .pop()
        .unwrap()
        .into_parts();
    assert_eq!(records.iter().len(), 3);
    assert_eq!(
        records
            .iter()
            .map(|record| record.lamport())
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
}

fn logs(repo: &GixFixture, ty: EntityType) -> usize {
    Store::open(repo.open())
        .unwrap()
        .snapshot()
        .unwrap()
        .logs(ty)
        .unwrap()
        .len()
}
