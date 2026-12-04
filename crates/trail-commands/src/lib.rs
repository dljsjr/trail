use std::{
    collections::BTreeMap,
    error::Error as StdError,
    fmt::Display,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use state::State;
use trail_backend_gix::{CommitMeta, Git};
use trail_config::MinKeyLength;
use trail_id::EntityId;
use trail_identity::Identity;
use trail_layout::Tips;
use trail_schema::Schema;
use trail_store::{RefObserver, Store};

mod conflicts;
mod hand_edits;
mod history;
mod project;
mod state;
mod sync;
mod task;
mod view;
mod write;

pub use conflicts::{ConflictNote, ConflictNoteKind, ConflictSides, ConflictView, PlacementView};
pub use hand_edits::FileRefusal;
pub use history::{Change, ConflictTarget, Content, Detail, Envelope, FieldValue, Set, TargetPart};
pub use sync::{Integrated, SyncReport};
pub use task::TaskFilter;
pub use view::{Label, ProjectView, RelationView, StoreView, TaskView};

type BoxError = Box<dyn StdError + Send + Sync>;
type Wait = Box<dyn Fn(&dyn Display)>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Store(#[from] trail_store::Error),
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
    CheckTaskFiles(TaskFilesError),

    #[error("Couldn't import edits to task files")]
    Rejected {
        edits: Vec<RejectedEdit>,
        /// Whether the command's own change was saved before Trail found the edits.
        change_saved: bool,
    },
    #[error("Saved your change, but couldn't update the task files")]
    WriteTaskFiles(#[source] TaskFilesError),
}

/// The clone's setting is read and changed under the same lock as the entity write.
pub trait IdentityConfig {
    fn identity(&self) -> Result<Option<EntityId>, BoxError>;
    fn user(&self) -> Result<Identity, BoxError>;
    fn set_identity(&self, identity: EntityId) -> Result<(), BoxError>;
}

pub type TaskFilesError = Box<dyn StdError + Send + Sync>;

pub struct FileContents {
    pub entity: EntityId,
    pub bytes: Vec<u8>,
    pub body_in_conflict: bool,
}

pub type FilesByPath = BTreeMap<String, FileContents>;

#[derive(Debug)]
pub enum ReadCheck {
    Unchanged,
    Changed,
}

pub struct EditedFile {
    pub relative: String,
    pub entity: EntityId,
    pub bytes: Vec<u8>,
    pub base: Option<FileBase>,
}

pub struct FileBase {
    pub written: Tips,
    pub interrupted: Option<Tips>,
}

pub struct HandEdits {
    pub directory: PathBuf,
    pub recorded_tips: Vec<Tips>,
    pub changed: Vec<EditedFile>,
}

/// A changed file that Trail has compared with what it wrote.
pub struct CheckedFile {
    pub file: EditedFile,
    pub rejected: bool,
}

/// A file that Trail saved a copy of before it wrote the file again.
pub struct SetAside {
    /// The path relative to the task directory.
    pub relative: String,
    pub path: PathBuf,
    pub saved: PathBuf,
}

/// A hand edit that Trail didn't import.
#[derive(Debug)]
pub struct RejectedEdit {
    pub path: PathBuf,
    /// Where the edited file is saved.
    pub saved: PathBuf,
    pub reason: FileRefusal,
}

/// The session scans and updates files under the lock. Reads check for a
/// mismatch before taking the lock.
pub trait TaskFiles {
    fn check_unchanged(&mut self, _: Option<EntityId>) -> Result<ReadCheck, TaskFilesError> {
        Ok(ReadCheck::Unchanged)
    }

    /// Writes the files of `view`. A file may be replaced or removed if it
    /// holds what Trail wrote, or the bytes of a checked file. A rejected file,
    /// and any other bytes that the write would destroy, are saved aside first
    /// and returned.
    fn write(
        &mut self,
        view: &StoreView,
        checked: &[CheckedFile],
    ) -> Result<Vec<SetAside>, TaskFilesError>;

    fn contents(&self, _: &StoreView) -> Result<FilesByPath, TaskFilesError> {
        Ok(BTreeMap::new())
    }

    fn find_edits(&self, _: &FilesByPath) -> Result<Option<HandEdits>, TaskFilesError> {
        Ok(None)
    }

    /// Forgets what was written, when the store no longer has the commits it was
    /// written from.
    fn discard_manifest(&mut self) -> Result<(), TaskFilesError> {
        Ok(())
    }
}

impl TaskFiles for () {
    fn write(&mut self, _: &StoreView, _: &[CheckedFile]) -> Result<Vec<SetAside>, TaskFilesError> {
        Ok(Vec::new())
    }
}

pub struct Session<C, R> {
    store: Store,
    observer: Box<dyn RefObserver>,
    clone_config: C,
    task_files: R,
    schema: Schema,
    waiting: Wait,
}

impl<C: IdentityConfig, R: TaskFiles> Session<C, R> {
    pub fn init(
        backend: Git,
        clone_config: C,
        task_files: R,
        minimum: MinKeyLength,
        waiting: impl Fn(&dyn Display) + 'static,
    ) -> Result<Self, Error> {
        let user = clone_config.user().map_err(Error::IdentityConfig)?;
        let now = now()?;
        let meta = commit_meta(user.name(), user.email(), now, "Initialize Trail");
        let store = Store::init(backend, minimum, &meta, &waiting, &mut ())?;
        Ok(Self::open(store, clone_config, task_files, waiting))
    }

    pub fn open(
        store: Store,
        clone_config: C,
        task_files: R,
        waiting: impl Fn(&dyn Display) + 'static,
    ) -> Self {
        Self {
            store,
            observer: Box::new(()),
            clone_config,
            task_files,
            schema: Schema::format_1(),
            waiting: Box::new(waiting),
        }
    }

    /// Has `observer` hear of every ref movement of this session's writes.
    pub fn observing(mut self, observer: Box<dyn RefObserver>) -> Self {
        self.observer = observer;
        self
    }

    pub fn schema(&self) -> &Schema {
        &self.schema
    }

    /// The state that a read shows, after any changed task file of `entity`,
    /// or of every entity without one, has been imported.
    pub(crate) fn read(
        &mut self,
        entity: Option<EntityId>,
        state: Option<State>,
    ) -> Result<State, Error> {
        match self
            .task_files
            .check_unchanged(entity)
            .map_err(Error::CheckTaskFiles)?
        {
            ReadCheck::Unchanged => match state {
                Some(state) => Ok(state),
                None => State::read(&self.store),
            },
            ReadCheck::Changed => Ok(self.lock()?.state),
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
