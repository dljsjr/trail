use std::{
    error::Error as StdError,
    fmt::Display,
    time::{SystemTime, UNIX_EPOCH},
};

use trail_backend::{Backend, CommitMeta};
use trail_config::MinKeyLength;
use trail_id::EntityId;
use trail_identity::Identity;
use trail_store::Store;
use trail_vocab::Vocabulary;

mod git;
mod state;
mod task;
mod view;
mod write;

pub use git::GitBoard;
pub use task::TaskFilter;
pub use view::{BoardTips, BoardView, Label, ProjectView, RelationView, TaskView};

type BoxError = Box<dyn StdError + Send + Sync>;
type Wait = Box<dyn Fn(&dyn Display)>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot access the board store")]
    Store(#[from] trail_store::Error),
    #[error("this clone has tracking refs. Run trail sync to join the store.")]
    TrackedStore(#[source] trail_store::Error),
    #[error("invalid log for {entity}")]
    Log {
        entity: EntityId,
        #[source]
        source: trail_log::Error,
    },
    #[error("cannot read the Trail clone configuration")]
    GitConfig(#[from] trail_git_config::Error),
    #[error("cannot open the Trail Git backend")]
    OpenGit(#[from] trail_backend_gix::Error),
    #[error("cannot use this clone's identity")]
    IdentityConfig(#[source] BoxError),
    #[error(
        "trail.identity names {0}, which this store does not hold. Unset trail.identity or sync the missing identity."
    )]
    MissingIdentity(EntityId),
    #[error(
        "cannot change entity {0} because it contains operations this version does not understand. Update Trail."
    )]
    NewerData(EntityId),
    #[error("the identity is committed, but trail.identity was not saved")]
    SaveIdentity(#[source] BoxError),
    #[error("cannot use the system clock")]
    Time(#[from] std::time::SystemTimeError),
    #[error("cannot encode a board operation")]
    Encode(#[from] trail_op::Error),
    #[error("cannot create a project with key {0}: that key is already in use")]
    DuplicateProject(trail_keys::ProjectKey),
    #[error("project {0} was not found")]
    ProjectNotFound(trail_keys::ProjectKey),
    #[error("more than one project has key {0}")]
    AmbiguousProject(trail_keys::ProjectKey),
    #[error("task {0} has no known placement")]
    ParentPlacement(EntityId),
    #[error("identity {0} was not found")]
    IdentityNotFound(EntityId),
    #[error("there is no task change to write")]
    EmptyUpdate,
    #[error("cannot find the requested task")]
    Resolve(#[from] trail_keys::ResolveError),
    #[error("cannot change the task")]
    Task(#[from] trail_task::Error),
    #[error("cannot read the rendered board")]
    CheckRender(#[source] RenderError),
    #[error("the write is committed, but the board did not render")]
    Render(#[source] RenderError),
}

/// The clone's setting is read and changed under the same lock as the entity write.
pub trait IdentityConfig {
    fn identity(&self) -> Result<Option<EntityId>, BoxError>;
    fn user(&self) -> Result<Identity, BoxError>;
    fn set_identity(&self, identity: EntityId) -> Result<(), BoxError>;
}

pub type RenderError = Box<dyn StdError + Send + Sync>;

/// The board owns command ordering. Writes call `before_write` under the
/// clone lock before moving any ref and `after_write` after all commits, still
/// under that lock. Reads call `before_read` before showing stored state.
pub trait BoardRenderer {
    fn before_read(&mut self) -> Result<(), RenderError>;
    fn before_write(&mut self) -> Result<(), RenderError>;
    fn after_write(&mut self, board: &BoardView) -> Result<(), RenderError>;
}

impl BoardRenderer for () {
    fn before_read(&mut self) -> Result<(), RenderError> {
        Ok(())
    }
    fn before_write(&mut self) -> Result<(), RenderError> {
        Ok(())
    }
    fn after_write(&mut self, _: &BoardView) -> Result<(), RenderError> {
        Ok(())
    }
}

pub struct Board<B, C, R> {
    store: Store<B>,
    clone_config: C,
    renderer: R,
    vocabulary: Vocabulary,
    waiting: Wait,
}

impl<B: Backend, C: IdentityConfig, R: BoardRenderer> Board<B, C, R> {
    pub fn init(
        backend: B,
        clone_config: C,
        renderer: R,
        minimum: MinKeyLength,
        waiting: impl Fn(&dyn Display) + 'static,
    ) -> Result<Self, Error> {
        let user = clone_config.user().map_err(Error::IdentityConfig)?;
        let now = now()?;
        let meta = commit_meta(user.name(), user.email(), now, "Initialize Trail");
        let store =
            Store::init(backend, minimum, &meta, &waiting, &mut ()).map_err(
                |error| match error {
                    trail_store::Error::TrackedStore(_) => Error::TrackedStore(error),
                    _ => Error::Store(error),
                },
            )?;
        Ok(Self::open(store, clone_config, renderer, waiting))
    }

    pub fn open(
        store: Store<B>,
        clone_config: C,
        renderer: R,
        waiting: impl Fn(&dyn Display) + 'static,
    ) -> Self {
        Self {
            store,
            clone_config,
            renderer,
            vocabulary: Vocabulary::format_1(),
            waiting: Box::new(waiting),
        }
    }

    pub fn vocabulary(&self) -> &Vocabulary {
        &self.vocabulary
    }

    pub fn project_create(&mut self, draft: trail_project::Draft) -> Result<ProjectView, Error> {
        let (id, view) = self.write(|state, _, _| {
            if state.project_keys.values().any(|key| key == draft.key()) {
                return Err(Error::DuplicateProject(draft.key().clone()));
            }
            Ok(write::Command::create(
                trail_op::EntityType::Project,
                draft.create(),
                "Create project",
            )?)
        })?;
        Ok(view
            .projects
            .into_iter()
            .find(|project| project.id == id)
            .expect("new project is in the view"))
    }
}

fn now() -> Result<u64, Error> {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH)?;
    Ok(elapsed
        .as_millis()
        .try_into()
        .expect("clock fits the timestamp type"))
}

fn commit_meta<'a>(name: &'a str, email: &'a str, now: u64, message: &'a str) -> CommitMeta<'a> {
    CommitMeta {
        name,
        email,
        seconds: (now / 1000).try_into().expect("seconds fit i64"),
        message,
    }
}
