use std::{
    collections::BTreeMap,
    error::Error as StdError,
    fmt::Display,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use state::State;
use trail_backend::{Backend, CommitMeta};
use trail_config::MinKeyLength;
use trail_id::EntityId;
use trail_identity::Identity;
use trail_store::{RefObserver, Store};
use trail_vocab::Vocabulary;

mod conflicts;
mod drift;
mod history;
mod project;
mod state;
mod task;
mod view;
mod write;

pub use conflicts::{ConflictNote, ConflictNoteKind, ConflictSides, ConflictView, PlacementView};
pub use history::{Change, ConflictTarget, Content, Detail, Envelope, FieldValue, Set, TargetPart};
pub use task::TaskFilter;
pub use view::{BoardTips, BoardView, Label, ProjectView, RelationView, TaskView};

type BoxError = Box<dyn StdError + Send + Sync>;
type Wait = Box<dyn Fn(&dyn Display)>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Store(#[from] trail_store::Error),
    #[error("This repository already has Trail data from a remote, and Trail can't use it yet")]
    TrackedStore(#[source] trail_store::Error),
    #[error("The history of item {entity} isn't valid")]
    Log {
        entity: EntityId,
        #[source]
        source: trail_log::Error,
    },
    #[error(transparent)]
    IdentityConfig(BoxError),
    #[error("Git setting `trail.identity` names an identity that isn't in this repository: {0}")]
    MissingIdentity(EntityId),
    #[error("Can't change task `{0}`: it has changes from a newer version of Trail")]
    NewerData(String),
    #[error("Couldn't save your new identity in Git setting `trail.identity`")]
    SaveIdentity(#[source] BoxError),
    #[error("Couldn't read the system clock")]
    Time(#[from] std::time::SystemTimeError),
    #[error(transparent)]
    Encode(#[from] trail_op::Error),
    #[error("Project `{0}` already exists")]
    DuplicateProject(trail_keys::ProjectKey),
    #[error("No project has the key `{0}`")]
    ProjectNotFound(trail_keys::ProjectKey),
    #[error("More than one project has the key `{0}`")]
    AmbiguousProject(trail_keys::ProjectKey),
    #[error("The parent task {0} has no project to put the subtask in")]
    ParentPlacement(EntityId),
    #[error("No identity has the ID {0}")]
    IdentityNotFound(EntityId),
    #[error("Nothing to update")]
    EmptyUpdate,
    #[error(transparent)]
    Resolve(#[from] trail_keys::ResolveError),
    #[error(transparent)]
    Task(#[from] trail_task::Error),
    #[error(transparent)]
    CheckRender(RenderError),
    #[error("Trail's record of the task files has an invalid Git commit ID: {0}")]
    RecordedTip(String),
    #[error("Can't use this task file: {}", path.display())]
    HeldEdit {
        path: PathBuf,
        #[source]
        source: std::sync::Arc<drift::FileRefusal>,
    },
    #[error("Saved your change, but couldn't update the task files")]
    Render(#[source] RenderError),
}

/// The clone's setting is read and changed under the same lock as the entity write.
pub trait IdentityConfig {
    fn identity(&self) -> Result<Option<EntityId>, BoxError>;
    fn user(&self) -> Result<Identity, BoxError>;
    fn set_identity(&self, identity: EntityId) -> Result<(), BoxError>;
}

pub type RenderError = Box<dyn StdError + Send + Sync>;

pub struct RenderedPage {
    pub entity: EntityId,
    pub bytes: Vec<u8>,
}

pub type RenderedPages = BTreeMap<String, RenderedPage>;

pub struct DriftScan {
    pub directory: PathBuf,
    pub record: Option<trail_render_record::Record>,
    pub changed: BTreeMap<String, Vec<u8>>,
}

#[derive(Default)]
pub struct RenderUpdate {
    pub accepted: BTreeMap<String, trail_render_record::Hash>,
    pub pinned: BTreeMap<String, trail_render_record::Pinned>,
}

/// The board scans and updates files under the lock. Reads check for a
/// mismatch before taking the lock.
pub trait BoardRenderer {
    fn before_read(&mut self) -> Result<(), RenderError>;
    fn after_write(&mut self, board: &BoardView) -> Result<(), RenderError>;

    fn pages(&self, _: &BoardView) -> Result<RenderedPages, RenderError> {
        Ok(BTreeMap::new())
    }

    fn scan(&self, _: &RenderedPages) -> Result<Option<DriftScan>, RenderError> {
        Ok(None)
    }

    fn after_import(&mut self, _: &BoardView, _: RenderUpdate) -> Result<(), RenderError> {
        Ok(())
    }
}

impl BoardRenderer for () {
    fn before_read(&mut self) -> Result<(), RenderError> {
        Ok(())
    }
    fn after_write(&mut self, _: &BoardView) -> Result<(), RenderError> {
        Ok(())
    }
}

pub struct Board<B: Backend, C, R> {
    store: Store<B>,
    observer: Box<dyn RefObserver<B::Id>>,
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
            observer: Box::new(()),
            clone_config,
            renderer,
            vocabulary: Vocabulary::format_1(),
            waiting: Box::new(waiting),
        }
    }

    /// Has `observer` hear of every ref movement of the board's writes.
    pub fn observing(mut self, observer: Box<dyn RefObserver<B::Id>>) -> Self {
        self.observer = observer;
        self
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
