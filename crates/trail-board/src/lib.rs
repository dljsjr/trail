use std::{
    collections::BTreeMap,
    error::Error as StdError,
    fmt::Display,
    path::PathBuf,
    sync::Arc,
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
mod sync;
mod task;
mod view;
mod write;

pub use conflicts::{ConflictNote, ConflictNoteKind, ConflictSides, ConflictView, PlacementView};
pub use drift::FileRefusal;
pub use history::{Change, ConflictTarget, Content, Detail, Envelope, FieldValue, Set, TargetPart};
pub use sync::{Integrated, SyncReport};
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
    #[error("Can't {action} `{key}` while its file has an edit Trail can't import: {}", path.display())]
    HeldEdit {
        action: &'static str,
        key: String,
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
    pub body_in_conflict: bool,
}

pub type RenderedPages = BTreeMap<String, RenderedPage>;

#[derive(Debug)]
pub enum ReadCheck {
    Unchanged(Vec<ReadHeld>),
    Changed,
}

#[derive(Debug)]
pub struct ReadHeld {
    pub entity: EntityId,
    pub path: PathBuf,
    pub reason: trail_held_reason::Diagnostic,
}

pub struct EditedFile {
    pub relative: String,
    pub entity: EntityId,
    pub bytes: Vec<u8>,
    pub base: Option<FileBase>,
}

pub struct FileBase {
    pub rendered: BoardTips,
    pub intended: Option<BoardTips>,
}

pub struct DriftScan {
    pub directory: PathBuf,
    pub recorded_tips: Vec<BoardTips>,
    pub changed: Vec<EditedFile>,
}

pub struct CheckedFile {
    pub file: EditedFile,
    pub result: Result<(), Arc<FileRefusal>>,
}

pub enum Notice {
    Held {
        path: PathBuf,
        reason: Arc<FileRefusal>,
    },
    Skipped {
        key: String,
        path: PathBuf,
        reason: Arc<FileRefusal>,
    },
}

/// The board scans and updates files under the lock. Reads check for a
/// mismatch before taking the lock.
pub trait BoardRenderer {
    fn before_read(&mut self, _: Option<EntityId>) -> Result<ReadCheck, RenderError> {
        Ok(ReadCheck::Unchanged(Vec::new()))
    }
    fn after_write(&mut self, board: &BoardView) -> Result<(), RenderError>;

    fn pages(&self, _: &BoardView) -> Result<RenderedPages, RenderError> {
        Ok(BTreeMap::new())
    }

    fn scan(&self, _: &RenderedPages) -> Result<Option<DriftScan>, RenderError> {
        Ok(None)
    }

    fn after_import(&mut self, _: &BoardView, _: Vec<CheckedFile>) -> Result<(), RenderError> {
        Ok(())
    }
}

impl BoardRenderer for () {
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
    notices: Vec<Notice>,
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
            notices: Vec::new(),
        }
    }

    /// Has `observer` hear of every ref movement of the board's writes.
    pub fn observing(mut self, observer: Box<dyn RefObserver<B::Id>>) -> Self {
        self.observer = observer;
        self
    }

    pub fn take_notices(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.notices)
    }

    pub fn vocabulary(&self) -> &Vocabulary {
        &self.vocabulary
    }

    pub(crate) fn read(&mut self) -> Result<(State, drift::HeldFiles), Error> {
        self.read_files(None, None)
    }

    fn read_files(
        &mut self,
        entity: Option<EntityId>,
        state: Option<State>,
    ) -> Result<(State, drift::HeldFiles), Error> {
        match self
            .renderer
            .before_read(entity)
            .map_err(Error::CheckRender)?
        {
            ReadCheck::Unchanged(held) => {
                let state = match state {
                    Some(state) => state,
                    None => State::read(&self.store)?,
                };
                Ok((state, drift::HeldFiles::from_saved(held)))
            }
            ReadCheck::Changed => {
                let locked = self.lock_for_read()?;
                if entity.is_some() {
                    locked.held.note_all(locked.notices, entity);
                }
                Ok((locked.state, locked.held))
            }
        }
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
