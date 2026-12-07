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

#[test]
fn show_reuses_the_lookup_index_across_sessions_without_moving_the_ref() {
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
    let expected = session
        .task_create(
            &"APP".parse().unwrap(),
            None,
            trail_task::Draft {
                title: "Cache me".parse().unwrap(),
                kind: None,
                priority: None,
                body: Some("This body is not in the lookup index.".parse().unwrap()),
            },
            Default::default(),
        )
        .unwrap();
    let reference = expected.key.parse().unwrap();
    let tip = repo.open().tip().unwrap();
    let index = repo.path().join("trail/cache/index");

    assert_eq!(session.task_show(&reference).unwrap(), expected);
    let first = index
        .metadata()
        .expect("the first show should write a lookup index");
    let mut reopened = Session::open(
        Store::open(repo.open()).unwrap(),
        CloneConfig::default(),
        (),
        Rc::new(()),
        crate::schema(),
    );
    assert_eq!(reopened.task_show(&reference).unwrap(), expected);

    assert_eq!(index.metadata().unwrap().ino(), first.ino());
    assert_eq!(repo.open().tip().unwrap(), tip);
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
