use std::{error::Error as StdError, fmt::Display};

use trail_backend::{Backend, CommitMeta, Swap};
use trail_config::{Config, MinKeyLength};
use trail_id::{EntityId, OpId};
use trail_layout::StoreRef;
use trail_op::{EntityType, OpKind, Record};

mod shared;
mod snapshot;
mod stored_log;
mod transaction;
mod tree_edits;

pub use snapshot::{Snapshot, StoredLog};
pub use transaction::{Locked, NewOperation, Receipt, Txn};

pub struct Store<B> {
    backend: B,
    config: Config,
}

pub trait RefObserver<I> {
    fn moved(&mut self, name: StoreRef, old: Option<I>, new: I, appended: &[Record]);
}

impl<I> RefObserver<I> for () {
    fn moved(&mut self, _name: StoreRef, _old: Option<I>, _new: I, _appended: &[Record]) {}
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Trail isn't set up in this repository")]
    MissingConfig,
    #[error("Trail is already set up in this repository")]
    AlreadyInitialized,
    #[error("This repository's Trail data was written by a newer version of Trail (format {0})")]
    NewerConfig(u64),
    #[error("Git ref `{0}` exists")]
    TrackedStore(String),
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
    ConfigParents(String),
    #[error("Trail data is damaged: settings commit {commit} holds files other than config.json")]
    ConfigTree { commit: String },
    #[error("Trail data is damaged: config.json in commit {commit} isn't valid")]
    ConfigBytes {
        commit: String,
        #[source]
        source: trail_config::Error,
    },
    #[error("Trail data is damaged: Git tree {tree} has an unexpected layout")]
    Layout {
        tree: String,
        #[source]
        source: trail_layout::Error,
    },
    #[error("Trail data is damaged: Git tree {0} is empty")]
    EmptyTree(String),
    #[error("Trail data is damaged: the entries of Git tree {0} are out of order")]
    TreeOrder(String),
    #[error(
        "Trail data is damaged: entry `{}` in Git tree {tree} has unexpected mode {mode:o}",
        entry.escape_debug()
    )]
    TreeMode {
        tree: String,
        entry: String,
        mode: u16,
    },
    #[error(
        "Trail data is damaged: `{}` in Git tree {tree} isn't a valid history part name",
        name.escape_debug()
    )]
    ChunkName {
        tree: String,
        name: String,
        #[source]
        source: trail_prolly::NameError,
    },
    #[error(transparent)]
    Prolly(#[from] trail_prolly::Error),
    #[error("Trail data is damaged: change {0} is stored in the wrong history")]
    WrongRecord(OpId),
    #[error("Trail data is damaged: the history of item {entity} in Git tree {tree} isn't valid")]
    InvalidLog {
        entity: EntityId,
        tree: String,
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
    #[error(transparent)]
    Encode(#[from] trail_op::Error),
    #[error("Trail data is damaged: index node {0} holds both history parts and index trees")]
    MixedNode(String),
    #[error(transparent)]
    Backend(Box<dyn StdError + Send + Sync>),
    #[error("Something else changed Git ref `{name}` while Trail was writing to it")]
    RefMoved {
        name: StoreRef,
        expected: Option<String>,
        actual: Option<String>,
    },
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
    match rest {
        [] => format!("`{first}` exists"),
        [second] => format!("`{first}` and `{second}` exist"),
        [middle @ .., last] => {
            let middle: String = middle.iter().map(|name| format!(", `{name}`")).collect();
            format!("`{first}`{middle}, and `{last}` exist")
        }
    }
}

impl Error {
    fn backend(source: impl StdError + Send + Sync + 'static) -> Self {
        Self::Backend(Box::new(source))
    }
}

impl<B: Backend> Store<B> {
    pub fn open(backend: B) -> Result<Self, Error> {
        let config = shared::read(&backend)?;
        Ok(Self { backend, config })
    }

    pub fn init(
        backend: B,
        min_key_length: MinKeyLength,
        meta: &CommitMeta<'_>,
        waiting: impl FnOnce(&dyn Display),
        observer: &mut dyn RefObserver<B::Id>,
    ) -> Result<Self, Error> {
        let config = {
            let guard = backend.lock(waiting).map_err(Error::backend)?;
            shared::create(&backend, &guard, min_key_length, meta, observer)?
        };
        Ok(Self { backend, config })
    }

    pub fn config(&self) -> Config {
        self.config
    }

    pub fn tip(&self, name: StoreRef) -> Result<Option<B::Id>, Error> {
        self.backend.tip(name).map_err(Error::backend)
    }
}

fn move_ref<B: Backend>(
    backend: &B,
    guard: &B::Guard<'_>,
    name: StoreRef,
    old: Option<B::Id>,
    new: B::Id,
    appended: &[Record],
    observer: &mut dyn RefObserver<B::Id>,
) -> Result<(), Error> {
    match backend
        .compare_and_swap(guard, name, old, new)
        .map_err(Error::backend)?
    {
        Swap::Moved => {
            observer.moved(name, old, new, appended);
            Ok(())
        }
        Swap::Stale { actual } => Err(Error::RefMoved {
            name,
            expected: old.map(|id| id.to_string()),
            actual: actual.map(|id| id.to_string()),
        }),
    }
}
