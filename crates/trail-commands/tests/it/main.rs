// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::panic, clippy::unwrap_used)]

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

use trail_commands::{IdentityConfig, Session};
use trail_id::EntityId;
use trail_identity::Identity;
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
        Rc::new(()),
        schema.clone(),
        Box::new(()),
    )
    .unwrap();

    assert!(std::ptr::eq(session.schema(), schema.as_ref()));
}

fn project(key: &str) -> trail_project::Draft {
    trail_project::Draft::new(key.parse().unwrap(), key.parse().unwrap(), None, None)
}

#[test]
fn refuses_a_duplicate_project_key_without_moving_the_ref() {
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
    let tip = repo.open().tip().unwrap();

    assert!(
        matches!(session.project_create(project("APP")), Err(trail_commands::Error::DuplicateProject(key)) if key.as_str() == "APP")
    );
    assert_eq!(repo.open().tip().unwrap(), tip);
}

#[test]
fn creates_a_project_in_a_new_store() {
    let repo = GixFixture::new();
    let mut session = Session::init(
        repo.open(),
        CloneConfig::default(),
        Rc::new(()),
        crate::schema(),
        Box::new(()),
    )
    .unwrap();

    let project = session.project_create(project("APP")).unwrap();

    assert_eq!(project.key.as_str(), "APP");
    assert_eq!(project.name.as_str(), "APP");
    assert_eq!(project.created_at, project.updated_at);
    let store = trail_store::Store::open(repo.open()).unwrap();
    assert!(
        store
            .snapshot()
            .unwrap()
            .log(trail_op::EntityType::Project, project.id)
            .unwrap()
            .is_some()
    );
}
