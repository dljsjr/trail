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
        assert_eq!(entity.entity, id);
        let operation = entity.records.first().operation();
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
    let mut session = Session::init(
        repo.open(),
        config,
        Rc::new(()),
        crate::schema(),
        Box::new(()),
    )
    .unwrap();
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
        .find(|log| log.entity == project_id)
        .unwrap();
    let operation = first.records.first().operation();
    assert_eq!(operation.origin().author(), Some(identity));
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
    let mut session = Session::init(
        repo.open(),
        config,
        Rc::new(()),
        crate::schema(),
        Box::new(()),
    )
    .unwrap();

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
        Box::new(()),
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
    let records = store
        .snapshot()
        .unwrap()
        .logs(EntityType::Task)
        .unwrap()
        .pop()
        .unwrap()
        .records;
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
