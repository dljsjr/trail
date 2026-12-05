use std::{cell::RefCell, collections::BTreeSet, io, rc::Rc};

use trail_backend_gix::CommitMeta;
use trail_commands::{Error, IdentityConfig, Session, TaskFiles, TaskFilesError};
use trail_id::EntityId;
use trail_identity::Identity;
use trail_jcs::Value;
use trail_op::{EntityType, OpKind};
use trail_store::{NewOperation, NewOrigin, Store};
use trail_task::Draft;
use trail_testkit::GixFixture;
use trail_views::StoreView;

use crate::{BoxError, CloneConfig, Failure, project};

const META: CommitMeta<'static> = CommitMeta {
    name: "Fixture",
    email: "fixture@example.com",
    seconds: 1,
    message: "Seed a future operation",
};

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
        let operation = entity.records[0].operation();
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
        (),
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
    let operation = first.records[0].operation();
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
        (),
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
        (),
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
    assert_eq!(records.len(), 3);
    assert_eq!(
        records
            .iter()
            .map(|record| record.lamport())
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
}

#[test]
fn a_missing_entity_stops_the_read() {
    let repo = GixFixture::new();
    let mut session = Session::init(
        repo.open(),
        CloneConfig::default(),
        (),
        Rc::new(()),
        crate::schema(),
        Box::new(()),
    )
    .unwrap();
    let missing: EntityId = format!("{:0<52}", "a1").parse().unwrap();
    let payload = trail_payload::encode_create(trail_payload::Create {
        fields: [
            (
                "status".parse().unwrap(),
                Value::String("NEEDS REVIEW".into()),
            ),
            (
                "title".parse().unwrap(),
                Value::String("Partial task".into()),
            ),
            ("priority".parse().unwrap(), Value::String("MEDIUM".into())),
            (
                "reporter".parse().unwrap(),
                Value::String(missing.to_string()),
            ),
            (
                "assignee".parse().unwrap(),
                Value::String(missing.to_string()),
            ),
        ]
        .into(),
        body: String::new(),
        placement: Some(trail_payload::Placement {
            kind: "SUBTASK".into(),
            project: missing,
            parent: Some(missing),
        }),
    })
    .unwrap();
    let store = Store::open(repo.open()).unwrap();
    let lock = store.lock(|_| {}).unwrap();
    let mut txn = lock.txn().unwrap();
    let task = txn
        .append(
            EntityType::Task,
            None,
            vec![NewOperation {
                kind: OpKind::Create,
                payload,
                origin: NewOrigin::Command(missing),
                ts: 100_u64.try_into().unwrap(),
                resolves: Default::default(),
            }],
        )
        .unwrap()[0]
        .entity();
    txn.commit(&META, &mut ()).unwrap();
    drop(lock);

    let error = session
        .task_show(&task.to_string().parse().unwrap())
        .unwrap_err();
    use std::error::Error as _;
    assert!(error.to_string().contains(&task.to_string()), "{error}");
    assert!(
        error
            .source()
            .unwrap()
            .to_string()
            .contains(&missing.to_string()),
        "{error}"
    );
}

struct UnreadableFiles;

impl TaskFiles for UnreadableFiles {
    fn check_unchanged(
        &mut self,
        _: Option<&BTreeSet<EntityId>>,
    ) -> Result<trail_commands::ReadCheck, TaskFilesError> {
        Err(Failure("Couldn't read APP/a.md".into()).into())
    }
    fn find_edits(
        &self,
        _: &trail_commands::FilesByPath,
    ) -> Result<Option<trail_commands::HandEdits>, TaskFilesError> {
        Err(Failure("Couldn't read APP/a.md".into()).into())
    }
    fn write(
        &mut self,
        _: &StoreView,
        _: Vec<trail_commands::CheckedFile>,
    ) -> Result<Vec<trail_commands::RejectedEdit>, TaskFilesError> {
        panic!("cannot write over unreadable task files")
    }
}

#[test]
fn a_failed_file_scan_stops_a_command_before_any_refs_move() {
    let repo = GixFixture::new();
    let mut session = Session::init(
        repo.open(),
        CloneConfig::default(),
        UnreadableFiles,
        Rc::new(()),
        crate::schema(),
        Box::new(()),
    )
    .unwrap();

    let error = session.project_create(project("APP")).unwrap_err();

    assert!(matches!(error, Error::CheckTaskFiles(_)));
    assert_eq!(logs(&repo, EntityType::Identity), 0);
    assert_eq!(logs(&repo, EntityType::Project), 0);
    assert!(matches!(
        session.task_list(Default::default()),
        Err(Error::CheckTaskFiles(_))
    ));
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
