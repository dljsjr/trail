use std::{error::Error as StdError, fmt::Display};

use trail_backend_gix::{CommitMeta, Git, Guard, Swap, TrackingTips};
use trail_config::{Config, ConfigMatch, MinKeyLength, compare};
use trail_id::{EntityId, OpId};
use trail_layout::{RemoteName, StoreRef};
use trail_object_id::ObjectId;
use trail_op::{EntityType, OpKind, Record};
use trail_recovery::{Classified, Recover, Recovery};

mod added;
mod integration;
mod shared;
mod snapshot;
mod stored_log;
mod transaction;
mod tree_edits;

pub use integration::{Integration, MergeAuthor, MergeLog, MergeObserver};
pub use snapshot::{Snapshot, StoredLog};
pub use transaction::{Locked, NewOperation, Receipt, Txn};

pub struct Store {
    backend: Git,
    config: Config,
}

/// How a store ref moved (SDD 5.1).
#[derive(Debug, Clone, Copy)]
pub enum Movement<'a> {
    /// A write moved the ref to a new commit on `old`, or to its first one,
    /// which appends these records.
    Write { appended: &'a [Record] },
    /// Any other movement: the creation of the settings, a fast-forward, an
    /// adoption, or a merge. An observer reads what it brought from Git.
    Moved,
}

pub trait RefObserver {
    fn moved(
        &mut self,
        name: StoreRef,
        old: Option<ObjectId>,
        new: ObjectId,
        movement: Movement<'_>,
    );
}

impl RefObserver for () {
    fn moved(
        &mut self,
        _name: StoreRef,
        _old: Option<ObjectId>,
        _new: ObjectId,
        _movement: Movement<'_>,
    ) {
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Trail isn't set up in this repository")]
    MissingConfig,
    #[error("Neither this repository nor Git remote `{0}` has Trail data")]
    NoSyncStore(RemoteName),
    #[error("Can't sync with Git remote `{remote}`")]
    ConfigMismatch {
        remote: RemoteName,
        #[source]
        source: trail_config::ConfigMismatch,
    },
    #[error("Trail is already set up in this repository")]
    AlreadyInitialized,
    #[error("This repository's Trail data was written by a newer version of Trail (format {0})")]
    NewerConfig(u64),
    #[error(transparent)]
    Newer(#[from] trail_op::NewerData),
    #[error(
        "Trail isn't set up in this repository, but Git {} Trail data",
        holders(first, rest)
    )]
    TrackedStore {
        first: RemoteName,
        rest: Vec<RemoteName>,
    },
    #[error(
        "Trail isn't set up in this repository, and Git ref `{}` isn't from a remote that Trail can sync with",
        .0.escape_debug()
    )]
    TrackingRefName(String),
    #[error(
        "Trail data is damaged: Git ref `{config}` is missing, but {}",
        existing(*first, rest),
        config = StoreRef::Config
    )]
    OrphanedRefs {
        first: StoreRef,
        rest: Vec<StoreRef>,
    },
    #[error("Trail data is damaged: the settings commit {0} has a parent")]
    ConfigParents(ObjectId),
    #[error("Trail data is damaged: settings commit {commit} holds files other than config.json")]
    ConfigTree { commit: ObjectId },
    #[error("Trail data is damaged: config.json in commit {commit} isn't valid")]
    ConfigBytes {
        commit: ObjectId,
        #[source]
        source: trail_config::Error,
    },
    #[error("Trail data is damaged: Git tree {tree} has an unexpected layout")]
    Layout {
        tree: ObjectId,
        #[source]
        source: trail_layout::Error,
    },
    #[error("Trail data is damaged: Git tree {0} is empty")]
    EmptyTree(ObjectId),
    #[error("Trail data is damaged: the entries of Git tree {0} are out of order")]
    TreeOrder(ObjectId),
    #[error(
        "Trail data is damaged: entry `{}` in Git tree {tree} has unexpected mode {mode:o}",
        entry.escape_debug()
    )]
    TreeMode {
        tree: ObjectId,
        entry: String,
        mode: u16,
    },
    #[error(
        "Trail data is damaged: `{}` in Git tree {tree} isn't a valid history part name",
        name.escape_debug()
    )]
    ChunkName {
        tree: ObjectId,
        name: String,
        #[source]
        source: trail_prolly::NameError,
    },
    #[error(transparent)]
    Prolly(trail_prolly::Error),
    #[error(transparent)]
    Guard(#[from] trail_gc_guard::Error),
    #[error("Trail data is damaged: change {0} is stored in the wrong history")]
    WrongRecord(OpId),
    #[error("Trail data is damaged: the history of item {entity} in Git tree {tree} isn't valid")]
    InvalidLog {
        entity: EntityId,
        tree: ObjectId,
        #[source]
        source: Box<Error>,
    },
    #[error("A write needs at least one change")]
    EmptyTransaction,
    #[error("An append needs at least one change")]
    EmptyAppend,
    #[error(
        "{} {} change can't go on the {} Git ref",
        article(.actual.as_str()),
        .actual.as_str(),
        .expected.as_str()
    )]
    WrongType {
        expected: EntityType,
        actual: EntityType,
    },
    #[error("Item {0} didn't exist when the write started")]
    MissingEntity(EntityId),
    #[error("Item {0} already exists")]
    EntityExists(EntityId),
    #[error("A create change can't apply to existing item {0}")]
    CreateOnExistingItem(EntityId),
    #[error(
        "{} {} change has no item to apply to; the item's create change must come first",
        article(.0.as_str()),
        .0.as_str()
    )]
    ChangeWithoutItem(OpKind),
    #[error("Can't add merge changes outside a merge")]
    MergeAppend,
    #[error("Couldn't prepare the commit to combine Trail changes")]
    MergeAuthor(#[source] Box<dyn StdError + Send + Sync>),
    #[error("Trail data is damaged: the history of item {entity} from the Git remote isn't valid")]
    BroughtLog {
        entity: EntityId,
        #[source]
        source: Classified,
    },
    #[error("Couldn't combine changes for {entity}")]
    MergeObserver {
        entity: EntityId,
        #[source]
        source: Classified,
    },
    #[error(transparent)]
    Encode(#[from] trail_op::Error),
    #[error("Trail data is damaged: index node {0} holds both history parts and index trees")]
    MixedNode(ObjectId),
    #[error(transparent)]
    Backend(#[from] trail_backend_gix::Error),
    #[error("Something else changed Git ref `{name}` while Trail was writing to it")]
    RefMoved {
        name: StoreRef,
        expected: Option<ObjectId>,
        actual: Option<ObjectId>,
    },
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::NewerConfig(_) | Self::Newer(_) => Some(Recovery::UpdateTrail),
            Self::EmptyTransaction
            | Self::EmptyAppend
            | Self::WrongType { .. }
            | Self::MissingEntity(_)
            | Self::EntityExists(_)
            | Self::CreateOnExistingItem(_)
            | Self::ChangeWithoutItem(_)
            | Self::MergeAppend => Some(Recovery::Bug),
            Self::Prolly(error) => error.recovery(),
            Self::Guard(error) => error.recovery(),
            Self::Backend(error) => error.recovery(),
            Self::InvalidLog { source, .. } => source.recovery(),
            Self::BroughtLog { source, .. } | Self::MergeObserver { source, .. } => {
                source.recovery()
            }
            Self::MissingConfig
            | Self::NoSyncStore(_)
            | Self::ConfigMismatch { .. }
            | Self::AlreadyInitialized
            | Self::TrackedStore { .. }
            | Self::TrackingRefName(_)
            | Self::OrphanedRefs { .. }
            | Self::ConfigParents(_)
            | Self::ConfigTree { .. }
            | Self::ConfigBytes { .. }
            | Self::Layout { .. }
            | Self::EmptyTree(_)
            | Self::TreeOrder(_)
            | Self::TreeMode { .. }
            | Self::ChunkName { .. }
            | Self::WrongRecord(_)
            | Self::MergeAuthor(_)
            | Self::Encode(_)
            | Self::MixedNode(_)
            | Self::RefMoved { .. } => None,
        }
    }
}

/// The indefinite article that starts a sentence before `word`.
fn article(word: &str) -> &'static str {
    if word.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "An"
    } else {
        "A"
    }
}

/// The refs that exist, as an English list with its verb.
fn existing(first: StoreRef, rest: &[StoreRef]) -> String {
    let verb = if rest.is_empty() { "exists" } else { "exist" };
    format!("{} {verb}", list(&first, rest))
}

impl From<trail_prolly::Error> for Error {
    fn from(source: trail_prolly::Error) -> Self {
        match source {
            trail_prolly::Error::NewerOperation(newer) => newer.into(),
            other => Self::Prolly(other),
        }
    }
}

/// The remotes, as an English list.
fn holders(first: &RemoteName, rest: &[RemoteName]) -> String {
    let (noun, verb) = if rest.is_empty() {
        ("remote", "has")
    } else {
        ("remotes", "have")
    };
    format!("{noun} {} {verb}", list(first, rest))
}

/// An English list of names, each in backticks.
fn list<T: Display>(first: &T, rest: &[T]) -> String {
    match rest {
        [] => format!("`{first}`"),
        [second] => format!("`{first}` and `{second}`"),
        [middle @ .., last] => {
            let middle: String = middle.iter().map(|name| format!(", `{name}`")).collect();
            format!("`{first}`{middle}, and `{last}`")
        }
    }
}

impl Store {
    pub fn open(backend: Git) -> Result<Self, Error> {
        let config = shared::read(&backend)?;
        Ok(Self { backend, config })
    }

    pub fn init(
        backend: Git,
        min_key_length: MinKeyLength,
        meta: &CommitMeta<'_>,
        waiting: impl Fn(&dyn Display),
        observer: &mut dyn RefObserver,
    ) -> Result<Self, Error> {
        let config = {
            let lock = HeldLock::acquire(&backend, waiting)?;
            shared::create(&backend, &lock, min_key_length, meta, observer)?
        };
        Ok(Self { backend, config })
    }

    pub fn open_or_join(
        backend: Git,
        remote: &RemoteName,
        tracking: &TrackingTips,
        waiting: impl Fn(&dyn Display),
        observer: &mut dyn RefObserver,
    ) -> Result<(Self, bool), Error> {
        let name = StoreRef::Config;
        if let Some(id) = backend.tip(name)? {
            let config = shared::read_at(&backend, id)?;
            return Ok((Self { backend, config }, false));
        }
        let (config, joined) = {
            let lock = HeldLock::acquire(&backend, waiting)?;
            let local = backend.tip(name)?;
            if local.is_none() {
                shared::refuse_orphaned_refs(&backend)?;
            }
            match compare_config(remote, local, tracking)? {
                ConfigMatch::Join(id) => {
                    let config = shared::read_at(&backend, id)?;
                    move_ref(&backend, &lock, name, None, id, Movement::Moved, observer)?;
                    (config, true)
                }
                ConfigMatch::Same(_) | ConfigMatch::Empty(_) => {
                    let id = local.expect("the comparison found a local config");
                    (shared::read_at(&backend, id)?, false)
                }
                ConfigMatch::NoStore => return Err(Error::NoSyncStore(remote.clone())),
            }
        };
        Ok((Self { backend, config }, joined))
    }

    pub fn compare_config(
        &self,
        remote: &RemoteName,
        tracking: &TrackingTips,
    ) -> Result<ConfigMatch, Error> {
        compare_config(remote, self.tip(StoreRef::Config)?, tracking)
    }

    pub fn config(&self) -> Config {
        self.config
    }

    pub fn tip(&self, name: StoreRef) -> Result<Option<ObjectId>, Error> {
        self.backend.tip(name).map_err(Error::from)
    }
}

fn compare_config(
    remote: &RemoteName,
    local: Option<ObjectId>,
    tracking: &TrackingTips,
) -> Result<ConfigMatch, Error> {
    compare(
        remote,
        local,
        tracking.tip(StoreRef::Config),
        tracking.has_non_config_refs(),
    )
    .map_err(|source| Error::ConfigMismatch {
        remote: remote.clone(),
        source,
    })
}

/// Reports a wait to the user.
type Report<'a> = Box<dyn Fn(&dyn Display) + 'a>;

/// The writer lock, with where to report what a write under it waits for.
struct HeldLock<'a> {
    guard: Guard,
    waiting: Report<'a>,
}

impl<'a> HeldLock<'a> {
    fn acquire(backend: &'a Git, waiting: impl Fn(&dyn Display) + 'a) -> Result<Self, Error> {
        let guard = backend.lock(|message| waiting(message))?;
        Ok(Self {
            guard,
            waiting: Box::new(waiting),
        })
    }
}

/// The commit routine's last steps: every store ref moves here (invariant 8).
/// When the gc guard fails, the ref may have moved although the observer did
/// not hear of it, so no observer may count on hearing of every movement.
fn move_ref<'a>(
    backend: &Git,
    lock: &HeldLock<'a>,
    name: StoreRef,
    old: Option<ObjectId>,
    new: ObjectId,
    movement: Movement<'_>,
    observer: &mut dyn RefObserver,
) -> Result<(), Error> {
    match backend.compare_and_swap(&lock.guard, name, old, new)? {
        Swap::Moved => {
            trail_gc_guard::confirm(backend, &lock.guard, name, new, &lock.waiting)?;
            observer.moved(name, old, new, movement);
            Ok(())
        }
        Swap::Stale { actual } => Err(Error::RefMoved {
            name,
            expected: old,
            actual,
        }),
    }
}
