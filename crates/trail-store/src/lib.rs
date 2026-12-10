use std::fmt::Display;

use trail_backend_gix::{CommitMeta, Git, Guard, Swap};
use trail_config::{PushPermit, compare};
use trail_id::EntityId;
use trail_layout::{DATA_REF, RemoteName};
use trail_object_id::ObjectId;
use trail_op::{OpKind, Record};
use trail_recovery::{Classified, Recover, Recovery};

mod added;
mod history;
mod integration;
mod log_reads;
mod shared;
mod snapshot;
mod stored_log;
mod transaction;
mod tree_edits;

pub use added::{HistoryCommit, HistoryReader, HistoryTree};
pub use history::{EntityCommit, EntityHistory, EntityLog};
pub use integration::{Integration, MergeAuthor, MergeLog, MergeObserver, PendingMerge};
pub use log_reads::LogReads;
pub use snapshot::{Head, LogChange, LogLocation, Snapshot, StoredLog};
pub use transaction::{
    Appended, Locked, NewOperation, NewOrigin, Published, Receipt, Staging, Txn,
};

pub struct Store {
    backend: Git,
}

pub enum Opened {
    Existing(Store),
    Joined(Joined),
}

/// The adopted store and its writer guard. The caller records the adopted history
/// before returning the store to other writers.
pub struct Joined {
    store: Store,
    _guard: Guard,
}

impl Joined {
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Releases the adoption lock.
    pub fn into_store(self) -> Store {
        self.store
    }
}

/// How a store ref moved.
#[derive(Debug, Clone, Copy)]
pub enum Movement<'a> {
    /// The publisher knows all records this movement introduced. The first
    /// commit contains only the configuration and introduces none.
    KnownIntroductions { appended: &'a [Record] },
    /// A fast-forward, adoption, or merge. Find introductions in Git history.
    NeedsHistoryWalk,
}

pub trait RefObserver {
    fn moved(&mut self, old: Option<ObjectId>, new: ObjectId, movement: Movement<'_>);
}

impl RefObserver for () {
    fn moved(&mut self, _old: Option<ObjectId>, _new: ObjectId, _movement: Movement<'_>) {}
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
    #[error(transparent)]
    Random(#[from] trail_nonce::RandomError),
    #[error("Couldn't plan the Git tree of a change")]
    TreePlan,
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
    #[error("Trail data is damaged: commit {commit} doesn't have a regular config.json file")]
    ConfigTree { commit: ObjectId },
    #[error("Can't combine Trail histories with different config.json files")]
    MergeConfig,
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
    #[error("Trail data is damaged: the history of item {entity} in Git tree {tree} isn't valid")]
    InvalidLog {
        entity: EntityId,
        tree: ObjectId,
        #[source]
        source: Box<Error>,
    },
    #[error("A write needs at least one change")]
    EmptyTransaction,
    #[error("A project write can't change a task")]
    TaskInProjectTransaction,
    #[error("An append needs at least one change")]
    EmptyAppend,
    #[error("The history is too long to append another change")]
    Lamport(#[from] trail_op::InvalidSpecInt),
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
    #[error("Something else changed Git ref `{DATA_REF}` while Trail was writing to it")]
    RefMoved {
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
            | Self::TaskInProjectTransaction
            | Self::MissingEntity(_)
            | Self::EntityExists(_)
            | Self::CreateOnExistingItem(_)
            | Self::ChangeWithoutItem(_)
            | Self::TreePlan => Some(Recovery::Bug),
            Self::Prolly(error) => error.recovery(),
            Self::Guard(error) => error.recovery(),
            Self::Backend(error) => error.recovery(),
            Self::InvalidLog { source, .. } => source.recovery(),
            Self::BroughtLog { source, .. } | Self::MergeObserver { source, .. } => {
                source.recovery()
            }
            Self::Random(_)
            | Self::MissingConfig
            | Self::NoSyncStore(_)
            | Self::ConfigMismatch { .. }
            | Self::AlreadyInitialized
            | Self::TrackedStore { .. }
            | Self::TrackingRefName(_)
            | Self::ConfigTree { .. }
            | Self::MergeConfig
            | Self::ConfigBytes { .. }
            | Self::Layout { .. }
            | Self::EmptyTree(_)
            | Self::TreeOrder(_)
            | Self::TreeMode { .. }
            | Self::ChunkName { .. }
            | Self::Encode(_)
            | Self::MixedNode(_)
            | Self::Lamport(_)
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
        let Some(tip) = backend.tip()? else {
            shared::refuse_unjoined_data(&backend)?;
            return Err(Error::MissingConfig);
        };
        Self::open_at(backend, tip)
    }

    fn open_at(backend: Git, tip: ObjectId) -> Result<Self, Error> {
        shared::read_at(&backend, tip)?;
        Ok(Self { backend })
    }

    pub fn init(
        backend: Git,
        meta: &CommitMeta<'_>,
        waiting: impl Fn(&dyn Display),
        observer: &mut dyn RefObserver,
    ) -> Result<Self, Error> {
        {
            let lock = HeldLock::acquire(&backend, waiting)?;
            shared::create(&backend, &lock, meta, observer)?;
        }
        Ok(Self { backend })
    }

    pub fn open_or_join(
        backend: Git,
        remote: &RemoteName,
        tracking: Option<ObjectId>,
        waiting: impl Fn(&dyn Display),
        merge: &mut impl MergeObserver,
        reads: &mut LogReads,
    ) -> Result<Opened, Error> {
        if let Some(tip) = backend.tip()? {
            return Self::open_at(backend, tip).map(Opened::Existing);
        }
        let lock = HeldLock::acquire(&backend, waiting)?;
        if let Some(tip) = backend.tip()? {
            return Self::open_at(backend, tip).map(Opened::Existing);
        }
        let id = tracking.ok_or_else(|| Error::NoSyncStore(remote.clone()))?;
        let store = Self { backend };
        let candidate = Head::read(&store.backend, id)?.snapshot()?;
        integration::check_brought(&candidate, None, merge, reads)?;
        move_ref(
            &store.backend,
            &lock,
            None,
            id,
            Movement::NeedsHistoryWalk,
            &mut (),
        )?;
        Ok(Opened::Joined(Joined {
            store,
            _guard: lock.guard,
        }))
    }

    pub fn compare_config(
        &self,
        remote: &RemoteName,
        tracking: Option<ObjectId>,
    ) -> Result<PushPermit, Error> {
        let backend = &self.backend;
        let tip = self.tip()?;
        let local = shared::read_at(backend, tip)?;
        let tracking = tracking
            .filter(|&id| id != tip)
            .map(|id| shared::read_at(backend, id))
            .transpose()?;
        compare(remote, local, tracking).map_err(|source| Error::ConfigMismatch {
            remote: remote.clone(),
            source,
        })
    }

    pub fn tip(&self) -> Result<ObjectId, Error> {
        self.backend.tip()?.ok_or(Error::MissingConfig)
    }
}

/// Reports a wait to the user.
type Report<'a> = Box<dyn Fn(&dyn Display) + 'a>;

/// The writer lock, with where to report what a write under it waits for.
struct HeldLock<'a> {
    guard: Guard,
    waiting: Report<'a>,
}

impl<'a> HeldLock<'a> {
    fn acquire(backend: &Git, waiting: impl Fn(&dyn Display) + 'a) -> Result<Self, Error> {
        let guard = backend.lock(|message| waiting(message))?;
        Ok(Self {
            guard,
            waiting: Box::new(waiting),
        })
    }
}

fn move_ref(
    backend: &Git,
    lock: &HeldLock<'_>,
    old: Option<ObjectId>,
    new: ObjectId,
    movement: Movement<'_>,
    observer: &mut dyn RefObserver,
) -> Result<(), Error> {
    publish_ref(backend, &lock.guard, old, new)?;
    confirm_ref(backend, lock, old, new, movement, observer)
}

fn publish_ref(
    backend: &Git,
    guard: &Guard,
    old: Option<ObjectId>,
    new: ObjectId,
) -> Result<(), Error> {
    match backend.compare_and_swap(guard, old, new)? {
        Swap::Moved => Ok(()),
        Swap::Stale { actual } => Err(Error::RefMoved {
            expected: old,
            actual,
        }),
    }
}

/// An error can leave the ref moved without notifying the observer.
fn confirm_ref(
    backend: &Git,
    lock: &HeldLock<'_>,
    old: Option<ObjectId>,
    new: ObjectId,
    movement: Movement<'_>,
    observer: &mut dyn RefObserver,
) -> Result<(), Error> {
    trail_gc_guard::confirm(backend, &lock.guard, new, &lock.waiting)?;
    observer.moved(old, new, movement);
    Ok(())
}
