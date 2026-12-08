use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error as StdError,
    fmt::Display,
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use trail_backend_gix::{CommitMeta, Git};
use trail_id::EntityId;
use trail_identity::Identity;
use trail_object_id::ObjectId;
use trail_op::Timestamp;
use trail_recovery::{Classified, Recover, Recovery};
use trail_schema::Schema;
use trail_store::{RefObserver, Store};
use trail_views::{Label, State, StoreView};

mod diagnostics;
mod hand_edits;
mod import_legacy;
mod md;
mod project;
mod relations;
mod rules;
mod search;
mod sync;
mod task;
mod write;

pub use diagnostics::Diagnostics;
pub use import_legacy::{ImportError, ImportMode, ImportReport, ImportTaskFiles};
pub use md::{ExportDocument, FileRefusal, MdDraft};
pub use relations::TaskRelations;
pub use rules::RuleRefusal;
pub use search::Query;
pub use sync::{Integrated, SyncReport};
pub use task::{Assignee, TaskFilter};

type BoxError = Box<dyn StdError + Send + Sync>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Store(#[from] trail_store::Error),
    #[error(transparent)]
    Index(#[from] trail_opindex::Error),
    #[error(transparent)]
    Entity(#[from] trail_entity::Error),
    #[error(transparent)]
    Views(trail_views::Error),
    #[error("Couldn't find item {0}, which this command had found")]
    Unlisted(EntityId),
    #[error("Trail prepared an invalid change for item {entity}")]
    StagedLog {
        entity: EntityId,
        #[source]
        source: trail_schema::LogError,
    },
    #[error(transparent)]
    IdentityConfig(BoxError),
    #[error("Git setting `trail.identity` names an identity that isn't in this repository: {0}")]
    MissingIdentity(EntityId),
    #[error("Git setting `trail.identity` can't name the reserved `UNASSIGNED` identity")]
    ReservedAuthor,
    #[error("Saved your change, but couldn't save the Git setting `trail.identity`")]
    SaveIdentity(#[source] BoxError),
    #[error("Couldn't read the system clock")]
    Time(#[from] std::time::SystemTimeError),
    #[error("The system clock is outside the range Trail supports")]
    TimeRange(#[source] trail_op::InvalidTimestamp),
    #[error(transparent)]
    Encode(#[from] trail_op::Error),
    #[error("Project `{0}` already exists")]
    DuplicateProject(trail_keys::ProjectKey),
    #[error("No project has the key `{0}`")]
    ProjectNotFound(trail_keys::ProjectKey),
    #[error("More than one project has the key `{0}`")]
    AmbiguousProject(trail_keys::ProjectKey),
    #[error("No identity has the ID {0}")]
    IdentityNotFound(EntityId),
    #[error("No identity matches `{}`", .0.escape_debug())]
    UnknownIdentity(String),
    #[error("More than one identity matches `{}`", .name.escape_debug())]
    AmbiguousIdentity {
        name: String,
        candidates: Vec<Label>,
    },
    #[error("Nothing to update")]
    EmptyUpdate,
    #[error("The `{relation}` list repeats task `{key}`")]
    RepeatedRelationPeer {
        relation: trail_payload::RelationType,
        key: String,
    },
    #[error("Couldn't write Markdown for task `{key}`")]
    WriteMarkdown {
        key: String,
        #[source]
        source: trail_file_format::Error,
    },
    #[error("Couldn't read Markdown that Trail wrote for task {task}")]
    ReadMarkdown {
        task: EntityId,
        #[source]
        source: trail_file_format::Error,
    },
    #[error(transparent)]
    DraftRefused(#[from] FileRefusal),
    #[error(transparent)]
    Resolve(#[from] trail_keys::ResolveError),
    #[error(transparent)]
    Task(#[from] trail_task::Error),
    #[error(transparent)]
    Rule(#[from] RuleRefusal),
    #[error(transparent)]
    Import(#[from] ImportError),
    #[error(transparent)]
    CheckTaskFiles(TaskFilesError),
    #[error("Couldn't read an identity label that Trail wrote for task {task}")]
    WrittenIdentity {
        task: EntityId,
        #[source]
        source: trail_hand_edits::WrittenIdentity,
    },

    #[error("Couldn't import edits to task files")]
    Rejected {
        edits: Vec<RejectedEdit>,
        /// Whether the command's own change was saved before Trail found the edits.
        change_saved: bool,
    },
    #[error("Saved your change, but couldn't update the task files")]
    WriteTaskFiles(#[source] TaskFilesError),
}

impl From<trail_views::Error> for Error {
    fn from(error: trail_views::Error) -> Self {
        match error {
            trail_views::Error::Store(error) => Self::Store(error),
            trail_views::Error::Entity(error) => Self::Entity(error),
            trail_views::Error::Resolve(error) => Self::Resolve(error),
            error @ (trail_views::Error::Unnamed(_)
            | trail_views::Error::UnnamedProject(_)
            | trail_views::Error::MissingIndexedTask(_)) => Self::Views(error),
        }
    }
}

impl From<trail_integration::Error<Error>> for Error {
    fn from(error: trail_integration::Error<Error>) -> Self {
        match error {
            trail_integration::Error::Store(error) => Self::Store(error),
            trail_integration::Error::Index(error) => Self::Index(error),
            trail_integration::Error::Author(error) => error,
        }
    }
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::StagedLog { .. }
            | Self::Unlisted(_)
            | Self::WriteMarkdown { .. }
            | Self::ReadMarkdown { .. }
            | Self::WrittenIdentity { .. } => Some(Recovery::Bug),
            Self::Entity(error) => error.recovery(),
            Self::Views(error) => error.recovery(),
            Self::Task(error) => error.recovery(),
            Self::Store(error) => error.recovery(),
            Self::Index(error) => error.recovery(),
            Self::CheckTaskFiles(error) | Self::WriteTaskFiles(error) => error.recovery(),
            Self::IdentityConfig(_)
            | Self::MissingIdentity(_)
            | Self::ReservedAuthor
            | Self::SaveIdentity(_)
            | Self::Time(_)
            | Self::TimeRange(_)
            | Self::Encode(_)
            | Self::DuplicateProject(_)
            | Self::ProjectNotFound(_)
            | Self::AmbiguousProject(_)
            | Self::IdentityNotFound(_)
            | Self::UnknownIdentity(_)
            | Self::AmbiguousIdentity { .. }
            | Self::EmptyUpdate
            | Self::RepeatedRelationPeer { .. }
            | Self::Resolve(_)
            | Self::Rule(_)
            | Self::DraftRefused(_)
            | Self::Import(_)
            | Self::Rejected { .. } => None,
        }
    }
}

/// The clone's setting is read and changed under the same lock as the entity write.
pub trait IdentityConfig {
    fn identity(&self) -> Result<Option<EntityId>, BoxError>;
    fn user(&self) -> Result<Identity, BoxError>;
    fn set_identity(&self, identity: EntityId) -> Result<(), BoxError>;
}

pub type TaskFilesError = Classified;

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
    /// The tip whose file the edit started from, if Trail knows.
    pub base: Option<ObjectId>,
}

pub struct HandEdits {
    pub directory: PathBuf,
    /// The tip that the task files were written from, if any were.
    pub recorded_tip: Option<ObjectId>,
    pub changed: Vec<EditedFile>,
}

/// A changed file that Trail has compared with what it wrote.
pub struct CheckedFile {
    pub file: EditedFile,
    /// Why Trail doesn't import the file, if it doesn't.
    pub refusal: Option<FileRefusal>,
}

/// A hand edit that Trail didn't import.
#[derive(Debug)]
pub struct RejectedEdit {
    pub path: PathBuf,
    /// Where the edited file is saved.
    pub saved: PathBuf,
    pub reason: FileRefusal,
    /// The file that Trail now writes for what the edited file showed, if it
    /// writes one. Another path than `path` once the display key changed.
    pub current: Option<PathBuf>,
}

/// The session scans and updates files under the lock. Reads check for a
/// mismatch before taking the lock.
pub trait TaskFiles {
    /// Checks recorded file owners in the supplied set, or all owners if absent.
    fn check_unchanged(
        &mut self,
        _: Option<&BTreeSet<EntityId>>,
    ) -> Result<ReadCheck, TaskFilesError> {
        Ok(ReadCheck::Unchanged)
    }

    /// Writes the files of `view`. A file may be replaced or removed if it
    /// holds what Trail wrote, or the bytes of a checked file. A refused file,
    /// and any other bytes that the write would destroy, are saved aside first
    /// and returned.
    fn write(
        &mut self,
        view: &StoreView,
        checked: Vec<CheckedFile>,
    ) -> Result<Vec<RejectedEdit>, TaskFilesError>;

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
    fn write(
        &mut self,
        _: &StoreView,
        _: Vec<CheckedFile>,
    ) -> Result<Vec<RejectedEdit>, TaskFilesError> {
        Ok(Vec::new())
    }
}

pub struct Session<C, R> {
    store: Store,
    observer: Box<dyn RefObserver>,
    clone_config: C,
    task_files: R,
    schema: Arc<Schema>,
    diagnostics: Rc<dyn Diagnostics>,
}

impl<C: IdentityConfig, R: TaskFiles> Session<C, R> {
    pub fn init(
        backend: Git,
        clone_config: C,
        task_files: R,
        diagnostics: Rc<dyn Diagnostics>,
        schema: Arc<Schema>,
        mut observer: Box<dyn RefObserver>,
    ) -> Result<Self, Error> {
        let user = clone_config.user().map_err(Error::IdentityConfig)?;
        let now = now()?;
        let meta = commit_meta(user.name(), user.email(), now, "Initialize Trail");
        let progress = |message: &dyn Display| diagnostics.progress(message);
        let store = Store::init(backend, &meta, progress, observer.as_mut())?;
        Ok(Self::open(store, clone_config, task_files, diagnostics, schema).observing(observer))
    }

    pub fn open(
        store: Store,
        clone_config: C,
        task_files: R,
        diagnostics: Rc<dyn Diagnostics>,
        schema: Arc<Schema>,
    ) -> Self {
        Self {
            store,
            observer: Box::new(()),
            clone_config,
            task_files,
            schema,
            diagnostics,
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

    /// The state that a read shows. If a scoped file changed, import under the
    /// lock before reading. Without a scope, check every recorded file.
    pub(crate) fn read(
        &mut self,
        scope: Option<&BTreeSet<EntityId>>,
        state: Option<State>,
    ) -> Result<State, Error> {
        match self.check_task_files(scope)? {
            ReadCheck::Unchanged => match state {
                Some(state) => Ok(state),
                None => Ok(State::read(&self.store, &self.schema)?),
            },
            ReadCheck::Changed => Ok(self.lock()?.state),
        }
    }

    fn check_task_files(&mut self, scope: Option<&BTreeSet<EntityId>>) -> Result<ReadCheck, Error> {
        self.task_files
            .check_unchanged(scope)
            .map_err(Error::CheckTaskFiles)
    }
}

fn now() -> Result<Timestamp, Error> {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH)?;
    let millis = u64::try_from(elapsed.as_millis())
        .map_err(|_| Error::TimeRange(trail_op::InvalidTimestamp))?;
    Timestamp::try_from(millis).map_err(Error::TimeRange)
}

fn commit_meta<'a>(
    name: &'a str,
    email: &'a str,
    now: Timestamp,
    message: &'a str,
) -> CommitMeta<'a> {
    CommitMeta {
        name,
        email,
        seconds: now.seconds(),
        message,
    }
}
