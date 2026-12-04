use std::rc::Rc;
mod durability;
mod history;
mod messages;
mod observer;
mod projects;
mod read;
mod tasks;

use std::cell::RefCell;
use std::error::Error;

use trail_commands::{
    CheckedFile, IdentityConfig, RejectedEdit, Session, StoreView, TaskFiles, TaskFilesError,
};
use trail_id::EntityId;
use trail_identity::Identity;
use trail_jcs::Value;
use trail_recovery::{Recover, Recovery};
use trail_testkit::GixFixture;

type BoxError = Box<dyn Error + Send + Sync>;

/// What a fake reports when it can't do its part.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct Failure(String);

impl Recover for Failure {
    fn recovery(&self) -> Option<Recovery> {
        None
    }
}

#[derive(Default)]
struct CloneConfig(RefCell<Option<EntityId>>);

impl IdentityConfig for CloneConfig {
    fn identity(&self) -> Result<Option<EntityId>, BoxError> {
        Ok(*self.0.borrow())
    }
    fn user(&self) -> Result<Identity, BoxError> {
        Ok(Identity::from_git_user(
            Some("Trail User".into()),
            Some("trail@example.com".into()),
        )?)
    }
    fn set_identity(&self, identity: EntityId) -> Result<(), BoxError> {
        self.0.replace(Some(identity));
        Ok(())
    }
}

fn schema() -> std::sync::Arc<trail_schema::Schema> {
    std::sync::Arc::new(trail_schema::Schema::format_1())
}

#[test]
fn the_session_uses_the_schema_given_by_the_caller() {
    let repo = GixFixture::new();
    let schema = schema();
    let session = Session::init(
        repo.open(),
        CloneConfig::default(),
        (),
        Default::default(),
        Rc::new(()),
        schema.clone(),
    )
    .unwrap();

    assert!(std::ptr::eq(session.schema(), schema.as_ref()));
}

fn project(key: &str) -> trail_project::Draft {
    trail_project::Draft::new(key.parse().unwrap(), key.parse().unwrap(), None, None)
}

#[derive(Default)]
struct FileWrites(Vec<StoreView>);

impl TaskFiles for &mut FileWrites {
    fn write(
        &mut self,
        view: &StoreView,
        _: Vec<CheckedFile>,
    ) -> Result<Vec<RejectedEdit>, TaskFilesError> {
        self.0.push(view.clone());
        Ok(Vec::new())
    }
}

#[test]
fn refuses_a_duplicate_project_key_without_writing_task_files_again() {
    let repo = GixFixture::new();
    let mut task_files = FileWrites::default();
    let mut session = Session::init(
        repo.open(),
        CloneConfig::default(),
        &mut task_files,
        Default::default(),
        Rc::new(()),
        crate::schema(),
    )
    .unwrap();
    session.project_create(project("APP")).unwrap();

    assert!(
        matches!(session.project_create(project("APP")), Err(trail_commands::Error::DuplicateProject(key)) if key.as_str() == "APP")
    );
    assert_eq!(task_files.0.len(), 1);
}

/// Finds that a file changed while the command wrote it.
struct ChangedDuringWrite;

impl TaskFiles for ChangedDuringWrite {
    fn write(
        &mut self,
        _: &StoreView,
        _: Vec<CheckedFile>,
    ) -> Result<Vec<RejectedEdit>, TaskFilesError> {
        Ok(vec![RejectedEdit {
            path: "tasks/APP/PROJECT.md".into(),
            saved: "tasks/.rejected/PROJECT.1.md".into(),
            reason: trail_commands::FileRefusal::LateEdit,
            current: None,
        }])
    }
}

#[test]
fn a_file_that_changed_during_a_write_fails_the_command_whose_change_is_saved() {
    let repo = GixFixture::new();
    let mut session = Session::init(
        repo.open(),
        CloneConfig::default(),
        ChangedDuringWrite,
        Default::default(),
        Rc::new(()),
        crate::schema(),
    )
    .unwrap();

    let error = session.project_create(project("APP")).unwrap_err();

    let trail_commands::Error::Rejected {
        edits,
        change_saved,
    } = error
    else {
        panic!("expected a rejected edit, not {error}");
    };
    assert!(change_saved);
    assert!(matches!(
        edits[0].reason,
        trail_commands::FileRefusal::LateEdit
    ));
    assert!(
        repo.open()
            .tip(trail_layout::StoreRef::Entity(
                trail_op::EntityType::Project
            ))
            .unwrap()
            .is_some()
    );
}

#[test]
fn creates_a_project_and_writes_its_file_in_a_new_store() {
    let repo = GixFixture::new();
    let mut task_files = FileWrites::default();
    let mut session = Session::init(
        repo.open(),
        CloneConfig::default(),
        &mut task_files,
        Default::default(),
        Rc::new(()),
        crate::schema(),
    )
    .unwrap();

    let project = session.project_create(project("APP")).unwrap();

    assert_eq!(project.key.unwrap().as_str(), "APP");
    assert_eq!(
        project.fields[&"name".parse().unwrap()],
        Value::String("APP".into())
    );
    assert_eq!(project.created_at, project.updated_at);
    assert!(project.created_at.is_some());
    assert_eq!(task_files.0.len(), 1);
    assert_eq!(task_files.0[0].projects[0].id, project.id);
    assert!(task_files.0[0].tips.projects.is_some());
    assert!(task_files.0[0].tips.identities.is_some());
}
