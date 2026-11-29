use std::{
    error::Error as StdError,
    fmt::Display,
    time::{SystemTime, UNIX_EPOCH},
};

use state::State;
use trail_backend::{Backend, CommitMeta};
use trail_config::MinKeyLength;
use trail_id::EntityId;
use trail_identity::Identity;
use trail_store::Store;
use trail_vocab::Vocabulary;

mod project;
mod state;
mod task;
mod view;
mod write;

pub use task::TaskFilter;
pub use view::{BoardTips, BoardView, Label, ProjectView, RelationView, TaskView};

type BoxError = Box<dyn StdError + Send + Sync>;
type Wait = Box<dyn Fn(&dyn Display)>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Store(#[from] trail_store::Error),
    #[error(
        "This repository already holds Trail data fetched from a remote (Git refs under refs/trail-remotes/). Trail cannot use it yet, so it did not set up new data here."
    )]
    TrackedStore(#[source] trail_store::Error),
    #[error("The history of the item {entity} is not valid.")]
    Log {
        entity: EntityId,
        #[source]
        source: trail_log::Error,
    },
    #[error("Trail cannot get your identity.")]
    IdentityConfig(#[source] BoxError),
    #[error(
        "The Git setting trail.identity names the identity {0}, but this repository has no such identity in its Trail data. Run `git config --unset trail.identity` to remove the setting."
    )]
    MissingIdentity(EntityId),
    #[error(
        "Trail cannot change the item {0}. It has changes that this version of Trail does not understand. Update Trail."
    )]
    NewerData(EntityId),
    #[error(
        "Trail saved your identity in its data, but it did not save the Git setting trail.identity."
    )]
    SaveIdentity(#[source] BoxError),
    #[error("Trail cannot read the system clock.")]
    Time(#[from] std::time::SystemTimeError),
    #[error("Trail cannot write the new change.")]
    Encode(#[from] trail_op::Error),
    #[error("A project with the key {0} already exists. Use a different key.")]
    DuplicateProject(trail_keys::ProjectKey),
    #[error("There is no project with the key {0}. Run `trail project list` to see the projects.")]
    ProjectNotFound(trail_keys::ProjectKey),
    #[error("More than one project has the key {0}.")]
    AmbiguousProject(trail_keys::ProjectKey),
    #[error("The parent task {0} has no known project.")]
    ParentPlacement(EntityId),
    #[error("There is no identity with the ID {0}.")]
    IdentityNotFound(EntityId),
    #[error(
        "There is no change to write. Give at least one field to change, such as --title or --status."
    )]
    EmptyUpdate,
    #[error(transparent)]
    Resolve(#[from] trail_keys::ResolveError),
    #[error(transparent)]
    Task(#[from] trail_task::Error),
    #[error(transparent)]
    CheckRender(RenderError),
    #[error("Trail saved the change, but it could not update the task files.")]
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
/// under that lock. Reads call `before_read` before showing stored state,
/// without the lock; when it fails, they take the lock and call it again.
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

    pub(crate) fn read(&mut self) -> Result<State, Error> {
        if self.renderer.before_read().is_err() {
            // A write that is in progress replaces files before it saves the
            // record. Under the lock none is, so this check is the one that
            // counts (SDD 4.3).
            let _lock = self.store.lock(&self.waiting)?;
            self.renderer.before_read().map_err(Error::CheckRender)?;
        }
        State::read(&self.store)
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
