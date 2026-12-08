use std::cell::RefCell;
use std::collections::BTreeSet;
use std::os::unix::fs::MetadataExt;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;
use std::{error::Error, fmt::Display};

use trail_commands::{
    CheckedFile, Diagnostics, FilesByPath, HandEdits, ReadCheck, RejectedEdit, Session, TaskFiles,
    TaskFilesError, TaskFilter,
};
use trail_id::EntityId;
use trail_store::Store;
use trail_testkit::GixFixture;
use trail_views::StoreView;

use crate::{CloneConfig, Failure, project};

mod written_identity;

fn board_for_show() -> (GixFixture, Session<CloneConfig, ()>) {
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
    (repo, session)
}

fn create_task(session: &mut Session<CloneConfig, ()>, title: &str) -> trail_views::TaskView {
    session
        .task_create(
            &"APP".parse().unwrap(),
            None,
            trail_task::Draft {
                title: title.parse().unwrap(),
                kind: None,
                priority: None,
                body: Some("This body is not in the lookup index.".parse().unwrap()),
            },
            Default::default(),
        )
        .unwrap()
}

fn reopen(repo: &GixFixture) -> Session<CloneConfig, ()> {
    Session::open(
        Store::open(repo.open()).unwrap(),
        CloneConfig::default(),
        (),
        Rc::new(()),
        crate::schema(),
    )
}

#[test]
fn show_reuses_the_lookup_index_across_sessions_without_moving_the_ref() {
    let (repo, mut session) = board_for_show();
    let expected = create_task(&mut session, "Cache me");
    let reference = expected.key.parse().unwrap();
    let tip = repo.open().tip().unwrap();
    let index = repo.path().join("trail/cache/index");

    assert_eq!(session.task_show(&reference).unwrap(), expected);
    let first = index
        .metadata()
        .expect("the first show should write a lookup index");
    assert_eq!(reopen(&repo).task_show(&reference).unwrap(), expected);

    assert_eq!(index.metadata().unwrap().ino(), first.ino());
    assert_eq!(repo.open().tip().unwrap(), tip);
}

#[test]
fn show_writes_and_reuses_a_state_record_only_for_the_requested_entity() {
    let (repo, mut session) = board_for_show();
    let expected = create_task(&mut session, "Selected");
    let peer = create_task(&mut session, "Not selected");
    let reference = expected.key.parse().unwrap();
    let records = repo.path().join("trail/cache/records");

    assert_eq!(session.task_show(&reference).unwrap(), expected);
    let record = records.join(expected.id.to_string());
    let first = record
        .metadata()
        .expect("show should write the selected entity's state record");
    assert!(!records.join(peer.id.to_string()).exists());
    assert_eq!(reopen(&repo).task_show(&reference).unwrap(), expected);
    assert_eq!(record.metadata().unwrap().ino(), first.ino());
}

#[test]
fn show_refuses_a_record_from_an_older_log_at_the_current_tree() {
    let (repo, mut session) = board_for_show();
    let initial = create_task(&mut session, "Old title");
    let reference = initial.key.parse().unwrap();
    session.task_show(&reference).unwrap();
    let record = repo
        .path()
        .join("trail/cache/records")
        .join(initial.id.to_string());
    let old = std::fs::read(&record).unwrap();
    let current = session
        .task_update(
            &reference,
            trail_task::Changes {
                title: Some("Current title".parse().unwrap()),
                ..Default::default()
            },
            Default::default(),
        )
        .unwrap();
    session.task_show(&reference).unwrap();
    std::fs::write(&record, old).unwrap();
    let index = repo.path().join("trail/cache/index");
    let index_inode = index.metadata().unwrap().ino();

    assert_eq!(reopen(&repo).task_show(&reference).unwrap(), current);

    assert_eq!(index.metadata().unwrap().ino(), index_inode);
}

#[test]
fn show_does_not_take_a_hit_when_git_has_effective_replacements() {
    let (repo, mut session) = board_for_show();
    let shown = create_task(&mut session, "Selected");
    let peer = create_task(&mut session, "Replaced");
    let reference = shown.key.parse().unwrap();
    session.task_show(&reference).unwrap();
    let store = Store::open(repo.open()).unwrap();
    let snapshot = store.snapshot().unwrap();
    let replaced = snapshot
        .log_id(trail_op::EntityType::Task, peer.id)
        .unwrap();
    let other = snapshot
        .log_id(trail_op::EntityType::Task, shown.id)
        .unwrap();
    let replacements = repo.path().join("refs/replace");
    std::fs::create_dir_all(&replacements).unwrap();
    std::fs::write(
        replacements.join(replaced.to_string()),
        format!("{other}\n"),
    )
    .unwrap();
    let store = Store::open(repo.open()).unwrap();
    let expected = trail_views::State::read(&store, &crate::schema())
        .err()
        .expect("replacing the peer log by a different entity's log should fail strict reads");

    let error = reopen(&repo).task_show(&reference).unwrap_err();

    assert_eq!(error.to_string(), expected.to_string());
}

#[test]
fn warm_show_checks_the_named_task_and_current_rule_peer_only() {
    let (repo, mut session) = board_for_show();
    let target = create_task(&mut session, "Selected");
    let peer = create_task(&mut session, "Open blocker");
    create_task(&mut session, "Unrelated");
    let reference = target.key.parse().unwrap();
    session
        .task_complete(
            &reference,
            session.schema().parse_task_resolution("DONE").unwrap(),
        )
        .unwrap();
    let store = Store::open(repo.open()).unwrap();
    let guard = store.lock(|_| {}).unwrap();
    let mut txn = guard.txn().unwrap();
    // This log is the result of integrating a new block into a completed task.
    let payload = trail_payload::encode_relation(trail_payload::Relation {
        relation: session.schema().blocker_relation().clone(),
        peer: peer.id,
    })
    .unwrap();
    txn.append(
        trail_op::EntityType::Task,
        Some(target.id),
        vec![trail_store::NewOperation {
            kind: trail_op::OpKind::AddRelation,
            ts: trail_op::Timestamp::EPOCH,
            payload,
            origin: trail_store::NewOrigin::Command(target.reporter.id),
            resolves: Default::default(),
        }],
    )
    .unwrap();
    txn.commit(
        &trail_backend_gix::CommitMeta {
            name: "Test User",
            email: "test@example.com",
            seconds: 0,
            message: "Integrate the blocker",
        },
        &mut (),
    )
    .unwrap();
    drop(guard);
    let initial = session.task_show(&reference).unwrap();
    assert!(
        matches!(&initial.rule_conflicts[..], [trail_views::RuleConflict::OpenBlocker { blocker, .. }] if blocker.id == peer.id)
    );
    let scopes = RecordScopes::default();
    let mut session = Session::open(
        store,
        CloneConfig::default(),
        &scopes,
        Rc::new(()),
        crate::schema(),
    );

    assert_eq!(session.task_show(&reference).unwrap(), initial);

    assert_eq!(*scopes.0.borrow(), [BTreeSet::from([target.id, peer.id])]);
}

#[derive(Default)]
struct RecordScopes(RefCell<Vec<BTreeSet<EntityId>>>);

impl TaskFiles for &RecordScopes {
    fn check_unchanged(
        &mut self,
        scope: Option<&BTreeSet<EntityId>>,
    ) -> Result<ReadCheck, TaskFilesError> {
        self.0.borrow_mut().push(scope.unwrap().clone());
        Ok(ReadCheck::Unchanged)
    }

    fn write(
        &mut self,
        _: &StoreView,
        _: Vec<CheckedFile>,
    ) -> Result<Vec<RejectedEdit>, TaskFilesError> {
        panic!("an unchanged read must not write task files");
    }
}

#[test]
fn an_unwritable_cache_reports_one_warning_and_still_shows_the_task() {
    let (repo, mut session) = board_for_show();
    let expected = create_task(&mut session, "Cache cannot be reached");
    let cache = repo.path().join("trail/cache");
    std::fs::write(&cache, b"A file blocks the cache directory").unwrap();
    let warnings = Rc::new(RecordWarnings::default());
    let mut session = Session::open(
        Store::open(repo.open()).unwrap(),
        CloneConfig::default(),
        (),
        warnings.clone(),
        crate::schema(),
    );

    assert_eq!(
        session.task_show(&expected.key.parse().unwrap()).unwrap(),
        expected
    );

    let warnings = warnings.0.borrow();
    let [warning] = warnings.as_slice() else {
        panic!("expected one cache warning: {warnings:?}");
    };
    assert!(
        warning.starts_with("Couldn't save Trail's local read cache:"),
        "{warning}"
    );
}

#[derive(Default)]
struct RecordWarnings(RefCell<Vec<String>>);

impl Diagnostics for RecordWarnings {
    fn progress(&self, _: &dyn Display) {}

    fn warn(&self, warning: &(dyn Error + 'static)) {
        self.0.borrow_mut().push(warning.to_string());
    }
}

#[test]
fn a_hand_edit_to_a_body_conflict_block_is_rejected() {
    let repo = GixFixture::new();
    let editing = Arc::new(AtomicBool::new(false));
    let task_files = BodyBlock {
        editing: editing.clone(),
        tip: None,
    };
    let mut session = Session::init(
        repo.open(),
        CloneConfig::default(),
        task_files,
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
            trail_task::Draft {
                title: "Task".parse().unwrap(),
                kind: None,
                priority: None,
                body: None,
            },
            Default::default(),
        )
        .unwrap();
    editing.store(true, Ordering::SeqCst);

    let error = session.task_show(&task.key.parse().unwrap()).unwrap_err();

    let trail_commands::Error::Rejected { edits, .. } = error else {
        panic!("expected a rejected edit, not {error}");
    };
    assert!(matches!(
        edits[0].reason,
        trail_commands::FileRefusal::Edit(trail_hand_edits::EditRefusal::ConflictBlock)
    ));
}

struct BodyBlock {
    editing: Arc<AtomicBool>,
    tip: Option<trail_object_id::ObjectId>,
}

impl TaskFiles for BodyBlock {
    fn check_unchanged(
        &mut self,
        _: Option<&BTreeSet<EntityId>>,
    ) -> Result<ReadCheck, TaskFilesError> {
        Ok(ReadCheck::Changed)
    }

    fn contents(&self, view: &StoreView) -> Result<FilesByPath, TaskFilesError> {
        let mut contents = FilesByPath::new();
        if let Some(task) = view.tasks.first() {
            let file = trail_file_format::TaskFile {
                project: "APP".into(),
                kind: "TASK".into(),
                parent: None,
                fields: vec![(
                    trail_schema::fields::TITLE,
                    trail_jcs::Value::String("Task".into()),
                )],
                created_at: task.created_at,
                updated_at: task.updated_at,
                relations: vec![],
                body: String::new(),
                rule_notes: vec![],
                conflicts: vec![trail_file_format::ConflictBlock::Body {
                    base: "Base".into(),
                    sides: vec!["One".into(), "Two".into()],
                }],
            };
            contents.insert(
                "APP/task.md".into(),
                trail_commands::FileContents {
                    entity: task.id,
                    bytes: file
                        .write()
                        .map_err(|error| Failure(error.to_string()))?
                        .into_bytes(),
                    body_in_conflict: true,
                },
            );
        }
        Ok(contents)
    }

    fn find_edits(&self, tip: &FilesByPath) -> Result<Option<HandEdits>, TaskFilesError> {
        if !self.editing.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let (relative, contents) = tip.first_key_value().unwrap();
        let bytes = std::str::from_utf8(&contents.bytes)
            .map_err(|error| Failure(error.to_string()))?
            .replace("\nOne\n", "\nEdited\n")
            .into_bytes();
        Ok(Some(HandEdits {
            directory: "tasks".into(),
            recorded_tip: None,
            changed: vec![trail_commands::EditedFile {
                relative: relative.clone(),
                entity: contents.entity,
                bytes,
                base: self.tip,
            }],
        }))
    }

    fn write(
        &mut self,
        view: &StoreView,
        checked: Vec<CheckedFile>,
    ) -> Result<Vec<RejectedEdit>, TaskFilesError> {
        self.tip = Some(view.tip);
        Ok(checked
            .into_iter()
            .filter_map(|checked| {
                Some(RejectedEdit {
                    path: checked.file.relative.into(),
                    saved: "saved".into(),
                    reason: checked.refusal?,
                    current: None,
                })
            })
            .collect())
    }
}

/// Reports a hand edit for as long as a write is in progress, as a reader that
/// compares files with a record that the writer is about to replace does.
struct DuringWrite {
    writing: Arc<AtomicBool>,
}

impl TaskFiles for DuringWrite {
    fn check_unchanged(
        &mut self,
        _: Option<&BTreeSet<EntityId>>,
    ) -> Result<ReadCheck, TaskFilesError> {
        Ok(ReadCheck::Changed)
    }

    fn find_edits(&self, _: &FilesByPath) -> Result<Option<HandEdits>, TaskFilesError> {
        assert!(
            !self.writing.load(Ordering::SeqCst),
            "must recheck files under the lock"
        );
        Ok(None)
    }

    fn write(
        &mut self,
        _: &StoreView,
        _: Vec<CheckedFile>,
    ) -> Result<Vec<RejectedEdit>, TaskFilesError> {
        Ok(Vec::new())
    }
}

/// Says when a command reports that it waits.
struct ReportsWait(mpsc::Sender<()>);

impl Diagnostics for ReportsWait {
    fn progress(&self, _: &dyn Display) {
        self.0.send(()).unwrap();
    }

    fn warn(&self, _: &(dyn Error + 'static)) {}
}

#[test]
fn a_read_that_sees_a_mismatch_waits_for_the_write_and_checks_again() {
    let repo = Arc::new(GixFixture::new());
    Session::init(
        repo.open(),
        CloneConfig::default(),
        (),
        Rc::new(()),
        crate::schema(),
        Box::new(()),
    )
    .unwrap();
    let writing = Arc::new(AtomicBool::new(true));
    let (waits, waiting) = mpsc::channel();
    let write = repo.open().lock(|_| {}).unwrap();

    let reader = std::thread::spawn({
        let repo = repo.clone();
        let writing = writing.clone();
        move || {
            let mut session = Session::open(
                Store::open(repo.open()).unwrap(),
                CloneConfig::default(),
                DuringWrite { writing },
                Rc::new(ReportsWait(waits)),
                crate::schema(),
            );
            session
                .task_list(TaskFilter::default())
                .map(|tasks| tasks.len())
        }
    });
    // The write ends only once the reader says that it waits for it.
    waiting
        .recv_timeout(Duration::from_secs(30))
        .expect("the reader never waited for the writer's lock");
    writing.store(false, Ordering::SeqCst);
    drop(write);

    assert_eq!(reader.join().unwrap().unwrap(), 0);
}
