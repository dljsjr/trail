mod durability;
mod history;
mod messages;
mod observer;
mod projects;
mod read;
mod tasks;

use std::cell::RefCell;
use std::error::Error;

use trail_backend_mem::Mem;
use trail_commands::{BoardRenderer, IdentityConfig, RenderError, Session, StoreView};
use trail_id::EntityId;
use trail_identity::Identity;
use trail_jcs::Value;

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
struct RenderLog(Vec<StoreView>);

impl BoardRenderer for &mut RenderLog {
    fn after_write(&mut self, view: &StoreView) -> Result<(), RenderError> {
        self.0.push(view.clone());
        Ok(())
    }
}

#[test]
fn refuses_a_duplicate_project_key_without_rendering_another_write() {
    let mut renderer = RenderLog::default();
    let mut session = Session::init(
        Mem::default(),
        CloneConfig::default(),
        &mut renderer,
        Default::default(),
        |_| {},
    )
    .unwrap();
    session.project_create(project("APP")).unwrap();

    assert!(
        matches!(session.project_create(project("APP")), Err(trail_commands::Error::DuplicateProject(key)) if key.as_str() == "APP")
    );
    assert_eq!(renderer.0.len(), 1);
}

#[test]
fn creates_and_renders_a_project_in_a_new_store() {
    let mut renderer = RenderLog::default();
    let mut session = Session::init(
        Mem::default(),
        CloneConfig::default(),
        &mut renderer,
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
    assert_eq!(renderer.0.len(), 1);
    assert_eq!(renderer.0[0].projects[0].id, project.id);
    assert!(renderer.0[0].tips.projects.is_some());
    assert!(renderer.0[0].tips.identities.is_some());
}
