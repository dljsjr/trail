use std::{cell::RefCell, io, rc::Rc};

use trail_backend_gix::CommitMeta;
use trail_commands::{Error, IdentityConfig, Session, StoreView, TaskFiles, TaskFilesError};
use trail_id::EntityId;
use trail_identity::Identity;
use trail_jcs::Value;
use trail_layout::StoreRef;
use trail_op::{CanonicalObject, EntityType, Form, OpKind, Source};
use trail_store::{NewOperation, Store};
use trail_task::{Changes, Draft};
use trail_testkit::GixFixture;

use crate::{BoxError, CloneConfig, project};

const PROJECTS: StoreRef = StoreRef::Entity(EntityType::Project);
const IDENTITIES: StoreRef = StoreRef::Entity(EntityType::Identity);
const TASKS: StoreRef = StoreRef::Entity(EntityType::Task);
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
        assert_eq!(self.repo.open().tip(PROJECTS).unwrap(), None);
        let records = Store::open(self.repo.open())
            .unwrap()
            .snapshot(EntityType::Identity)
            .unwrap()
            .logs()
            .unwrap();
        let [entity] = records.as_slice() else {
            panic!("expected one committed identity");
        };
        assert_eq!(entity.entity, id);
        let Form::Understood(understood) = entity.records[0].form() else {
            panic!("identity is understood");
        };
        assert_eq!(understood.author, None);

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
    let mut session = Session::init(repo.open(), config, (), Default::default(), |_| {}).unwrap();
    assert_eq!(repo.open().tip(IDENTITIES).unwrap(), None);

    let project_id = session.project_create(project("APP")).unwrap().id;
    let identity = saved.borrow()[0];
    let identity_tip = repo.open().tip(IDENTITIES).unwrap();
    assert!(identity_tip.is_some());
    session.project_create(project("DOCS")).unwrap();

    assert_eq!(*saved.borrow(), vec![identity]);
    assert_eq!(repo.open().tip(IDENTITIES).unwrap(), identity_tip);
    let store = Store::open(repo.open()).unwrap();
    let projects = store.snapshot(EntityType::Project).unwrap();
    let first = projects
        .logs()
        .unwrap()
        .into_iter()
        .find(|log| log.entity == project_id)
        .unwrap();
    let Form::Understood(understood) = first.records[0].form() else {
        panic!("project is understood");
    };
    assert_eq!(understood.author, Some(identity));
}

#[test]
fn a_config_write_failure_leaves_only_the_identity_committed() {
    let repo = GixFixture::new();
    let saved = Rc::new(RefCell::new(Vec::new()));
    let config = RecordingConfig {
        repo: &repo,
        saved: saved.clone(),
        fail: true,
    };
    let mut session = Session::init(repo.open(), config, (), Default::default(), |_| {}).unwrap();

    let error = session.project_create(project("APP")).unwrap_err();

    assert!(matches!(error, Error::SaveIdentity(_)));
    assert!(repo.open().tip(IDENTITIES).unwrap().is_some());
    assert_eq!(repo.open().tip(PROJECTS).unwrap(), None);
    assert!(saved.borrow().is_empty());
}

#[test]
fn reads_what_it_knows_but_refuses_writes_to_a_log_with_newer_data() {
    let repo = GixFixture::new();
    let mut session = Session::init(
        repo.open(),
        CloneConfig::default(),
        (),
        Default::default(),
        |_| {},
    )
    .unwrap();
    session.project_create(project("APP")).unwrap();
    let task = session
        .task_create(
            &"APP".parse().unwrap(),
            None,
            Draft {
                title: "Known title".parse().unwrap(),
                kind: None,
                priority: None,
                body: None,
            },
        )
        .unwrap();
    let reference = task.id.to_string().parse().unwrap();

    let store = Store::open(repo.open()).unwrap();
    let lock = store.lock(|_| {}).unwrap();
    let mut txn = lock.txn(EntityType::Task).unwrap();
    txn.append(
        Some(task.id),
        vec![NewOperation {
            entity_type: EntityType::Task,
            kind: OpKind::SetBody,
            payload: CanonicalObject::from_bytes(br#"{"body":"later","future_member":true}"#)
                .unwrap(),
            author: Some(task.reporter.unwrap().id),
            source: Source::Command,
            ts: 100,
            resolves: vec![],
            meta: None,
        }],
    )
    .unwrap();
    let tip = txn.commit(&META, &mut ()).unwrap().new;
    drop(lock);

    let view = session.task_show(&reference).unwrap();
    assert!(view.holds_newer_data);
    assert_eq!(
        view.fields[&"title".parse().unwrap()],
        Value::String("Known title".into())
    );
    assert!(view.body.is_empty());
    let error = session
        .task_update(
            &reference,
            Changes {
                body: Some("replace".parse().unwrap()),
                ..Changes::default()
            },
        )
        .unwrap_err();
    assert!(
        matches!(error, Error::NewerData(ref key) if *key == task.key),
        "{error}"
    );
    assert_eq!(repo.open().tip(TASKS).unwrap(), Some(tip));
}

#[test]
fn completing_a_task_publishes_both_fields_in_one_commit() {
    let repo = GixFixture::new();
    let mut session = Session::init(
        repo.open(),
        CloneConfig::default(),
        (),
        Default::default(),
        |_| {},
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
        )
        .unwrap();
    let before = repo.open().tip(TASKS).unwrap().unwrap();
    let resolution = session.schema().parse_task_resolution("WONTFIX").unwrap();

    session
        .task_complete(&task.id.to_string().parse().unwrap(), resolution)
        .unwrap();

    let after = repo.open().tip(TASKS).unwrap().unwrap();
    assert_eq!(repo.open().commit(after).unwrap().parents, vec![before]);
    let store = Store::open(repo.open()).unwrap();
    let records = store
        .snapshot(EntityType::Task)
        .unwrap()
        .logs()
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
fn reads_missing_references_and_preserves_wrong_form_fields() {
    let repo = GixFixture::new();
    let mut session = Session::init(
        repo.open(),
        CloneConfig::default(),
        (),
        Default::default(),
        |_| {},
    )
    .unwrap();
    let missing: EntityId = format!("{:0<52}", "a1").parse().unwrap();
    let payload = trail_payload::encode_create(trail_payload::Create {
        fields: [
            ("status".parse().unwrap(), Value::Bool(true)),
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
    let mut txn = lock.txn(EntityType::Task).unwrap();
    let task = txn
        .append(
            None,
            vec![NewOperation {
                entity_type: EntityType::Task,
                kind: OpKind::Create,
                payload,
                author: Some(missing),
                source: Source::Command,
                ts: 100,
                resolves: vec![],
                meta: None,
            }],
        )
        .unwrap()[0]
        .entity();
    txn.commit(&META, &mut ()).unwrap();
    drop(lock);

    let view = session
        .task_show(&task.to_string().parse().unwrap())
        .unwrap();

    assert_eq!(view.key, task.to_string());
    assert_eq!(view.fields[&"status".parse().unwrap()], Value::Bool(true));
    for label in [view.project, view.parent, view.assignee] {
        let label = label.unwrap();
        assert_eq!(label.full(), missing.to_string());
        assert!(label.name.is_none());
    }
}

struct UnreadableFiles;

impl TaskFiles for UnreadableFiles {
    fn check_unchanged(
        &mut self,
        _: Option<EntityId>,
    ) -> Result<trail_commands::ReadCheck, TaskFilesError> {
        Err(io::Error::other("Couldn't read APP/a.md").into())
    }
    fn find_edits(
        &self,
        _: &trail_commands::FilesByPath,
    ) -> Result<Option<trail_commands::HandEdits>, TaskFilesError> {
        Err(io::Error::other("Couldn't read APP/a.md").into())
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
        Default::default(),
        |_| {},
    )
    .unwrap();

    let error = session.project_create(project("APP")).unwrap_err();

    assert!(matches!(error, Error::CheckTaskFiles(_)));
    assert_eq!(repo.open().tip(IDENTITIES).unwrap(), None);
    assert_eq!(repo.open().tip(PROJECTS).unwrap(), None);
    assert!(matches!(
        session.task_list(Default::default()),
        Err(Error::CheckTaskFiles(_))
    ));
}
