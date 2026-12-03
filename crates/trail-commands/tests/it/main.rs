mod durability;
mod history;
mod messages;
mod observer;
mod projects;
mod read;
mod tasks;

use std::cell::RefCell;
use std::error::Error;

use trail_commands::{IdentityConfig, Session, StoreView, TaskFiles, TaskFilesError};
use trail_id::EntityId;
use trail_identity::Identity;
use trail_jcs::Value;
use trail_testkit::GixFixture;

type BoxError = Box<dyn Error + Send + Sync>;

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

fn project(key: &str) -> trail_project::Draft {
    trail_project::Draft::new(key.parse().unwrap(), key.parse().unwrap(), None, None, None)
}

#[derive(Default)]
struct FileWrites(Vec<StoreView>);

impl TaskFiles for &mut FileWrites {
    fn write(&mut self, view: &StoreView) -> Result<(), TaskFilesError> {
        self.0.push(view.clone());
        Ok(())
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
        |_| {},
    )
    .unwrap();
    session.project_create(project("APP")).unwrap();

    assert!(
        matches!(session.project_create(project("APP")), Err(trail_commands::Error::DuplicateProject(key)) if key.as_str() == "APP")
    );
    assert_eq!(task_files.0.len(), 1);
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
        |_| {},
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
