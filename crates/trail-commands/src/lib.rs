use std::{
    error::Error as StdError,
    fmt::Display,
    rc::Rc,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use trail_backend_gix::{CommitMeta, Git};
use trail_id::EntityId;
use trail_identity::Identity;
use trail_op::Timestamp;
use trail_recovery::{Recover, Recovery};
use trail_schema::Schema;
use trail_store::Store;

mod citations;
mod diagnostics;
mod import_legacy;
mod md;
mod project;
mod relations;
mod rules;
mod search;
mod sync;
mod task;
mod write;

pub use diagnostics::{Diagnostics, DivergenceWarning};
pub use import_legacy::{ImportError, ImportMode, ImportReport};
pub use md::{ExportDocument, FileRefusal, MdDraft};
pub use relations::TaskRelations;
pub use rules::RuleRefusal;
pub use search::Query;
pub use sync::{Integrated, SyncReport};
pub use task::{Assignee, MoveTo, TaskFilter};

type BoxError = Box<dyn StdError + Send + Sync>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Store(#[from] trail_store::Error),
    #[error(transparent)]
    Entity(#[from] trail_entity::Error),
    #[error(transparent)]
    Cache(#[from] trail_cache::Error),
    #[error(transparent)]
    CacheDoubt(trail_cache::Doubt),
    #[error("Couldn't find item {0}, which this command had found")]
    MissingStagedRow(EntityId),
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
    #[error("No project has the ID {0}")]
    ProjectIdNotFound(EntityId),
    #[error("More than one project has the key `{key}`")]
    AmbiguousProjectUpdate {
        key: trail_keys::ProjectKey,
        candidates: Vec<EntityId>,
    },
    #[error(transparent)]
    IdentityLookup(#[from] trail_identity_labels::LookupRefusal),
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
        source: trail_task_md::Error,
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
}

impl From<trail_views::Error> for Error {
    fn from(error: trail_views::Error) -> Self {
        match error {
            trail_views::Error::Store(error) => Self::Store(error),
            trail_views::Error::Entity(error) => Self::Entity(error),
            trail_views::Error::Resolve(error) => Self::Resolve(error),
            trail_views::Error::ProjectNotFound(key) => Self::ProjectNotFound(key),
            trail_views::Error::AmbiguousProject(key) => Self::AmbiguousProject(key),
            trail_views::Error::CacheDoubt(error) => Self::CacheDoubt(error),
            trail_views::Error::Cache(error) => Self::Cache(error),
        }
    }
}

impl From<trail_integration::Error<Error>> for Error {
    fn from(error: trail_integration::Error<Error>) -> Self {
        match error {
            trail_integration::Error::Store(error) => Self::Store(error),
            trail_integration::Error::Author(error) => error,
        }
    }
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::StagedLog { .. }
            | Self::MissingStagedRow(_)
            | Self::CacheDoubt(_)
            | Self::WriteMarkdown { .. } => Some(Recovery::Bug),
            Self::Entity(error) => error.recovery(),
            Self::Cache(error) => error.recovery(),
            Self::Store(error) => error.recovery(),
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
            | Self::ProjectIdNotFound(_)
            | Self::AmbiguousProjectUpdate { .. }
            | Self::IdentityLookup(_)
            | Self::Task(_)
            | Self::EmptyUpdate
            | Self::RepeatedRelationPeer { .. }
            | Self::Resolve(_)
            | Self::Rule(_)
            | Self::DraftRefused(_)
            | Self::Import(_) => None,
        }
    }
}

/// The clone's setting is read and changed under the same lock as the entity write.
pub trait IdentityConfig {
    fn identity(&self) -> Result<Option<EntityId>, BoxError>;
    fn user(&self) -> Result<Identity, BoxError>;
    fn set_identity(&self, identity: EntityId) -> Result<(), BoxError>;
}

pub struct Session<C> {
    store: Store,
    clone_config: C,
    schema: Arc<Schema>,
    diagnostics: Rc<dyn Diagnostics>,
}

impl<C: IdentityConfig> Session<C> {
    pub fn init(
        backend: Git,
        clone_config: C,
        diagnostics: Rc<dyn Diagnostics>,
        schema: Arc<Schema>,
    ) -> Result<Self, Error> {
        let user = clone_config.user().map_err(Error::IdentityConfig)?;
        let now = now()?;
        let meta = commit_meta(user.name(), user.email(), now, "Initialize Trail");
        let progress = |message: &dyn Display| diagnostics.progress(message);
        let store = Store::init(backend, &meta, progress)?;
        Ok(Self::open(store, clone_config, diagnostics, schema))
    }

    pub fn open(
        store: Store,
        clone_config: C,
        diagnostics: Rc<dyn Diagnostics>,
        schema: Arc<Schema>,
    ) -> Self {
        Self {
            store,
            clone_config,
            schema,
            diagnostics,
        }
    }

    pub fn schema(&self) -> &Schema {
        &self.schema
    }
}

impl<C> Session<C> {
    fn read_board<T>(
        &self,
        query: impl FnMut(&trail_views::PinnedBoard<'_>) -> Result<T, trail_views::Error>,
    ) -> Result<T, Error> {
        Ok(trail_views::PinnedBoard::read(
            &self.store,
            &self.schema,
            |message| self.diagnostics.progress(message),
            |warning| self.diagnostics.warn(warning),
            query,
        )?)
    }
}

fn now() -> Result<Timestamp, Error> {
    timestamp_at(SystemTime::now())
}

fn timestamp_at(time: SystemTime) -> Result<Timestamp, Error> {
    let elapsed = time.duration_since(UNIX_EPOCH)?;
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
