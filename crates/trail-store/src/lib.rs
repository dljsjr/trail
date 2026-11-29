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
    #[error(
        "The Git ref {0} does not exist, so Trail is not set up in this repository. Run `trail init` to set it up."
    )]
    MissingConfig(StoreRef),
    #[error("Trail is already set up here: the Git ref {0} exists.")]
    AlreadyInitialized(StoreRef),
    #[error("The Git ref {0} exists.")]
    TrackedStore(String),
    #[error("Some Trail data exists without shared settings. These Git refs exist: {0}")]
    OrphanedRefs(String),
    #[error(
        "Trail data is damaged: the commit {0} of the shared settings has a parent. It must have none."
    )]
    ConfigParents(String),
    #[error(
        "Trail data is damaged: the commit {commit} of the shared settings must hold only the file config.json."
    )]
    ConfigTree { commit: String },
    #[error("Trail data is damaged: the shared settings in the commit {commit} are not valid.")]
    ConfigBytes {
        commit: String,
        #[source]
        source: trail_config::Error,
    },
    #[error("Trail data is damaged: the layout of the Git tree {tree} is not valid.")]
    Layout {
        tree: String,
        #[source]
        source: trail_layout::Error,
    },
    #[error("Trail data is damaged: the Git tree {0} is empty.")]
    EmptyTree(String),
    #[error("Trail data is damaged: the entries of the Git tree {0} are not in order.")]
    TreeOrder(String),
    #[error(
        "Trail data is damaged: the entry {entry:?} in the Git tree {tree} has the unexpected mode {mode:o}."
    )]
    TreeMode {
        tree: String,
        entry: String,
        mode: u16,
    },
    #[error(
        "Trail data is damaged: the name {name:?} in the Git tree {tree} is not a valid history part name."
    )]
    ChunkName {
        tree: String,
        name: String,
        #[source]
        source: trail_prolly::NameError,
    },
    #[error(transparent)]
    Prolly(#[from] trail_prolly::Error),
    #[error(
        "Trail data is damaged: the change {0} belongs to another item, or to another kind of item, than its history."
    )]
    WrongRecord(OpId),
    #[error("The history of the item {entity} in the Git tree {tree} is not valid.")]
    InvalidLog {
        entity: EntityId,
        tree: String,
        #[source]
        source: Box<Error>,
    },
    #[error("A write needs at least one change.")]
    EmptyTransaction,
    #[error("An append needs at least one change.")]
    EmptyAppend,
    #[error("A change of type {} cannot go on the Git ref for {} items.",
        .actual.as_str(),
        .expected.as_str())]
    WrongType {
        expected: EntityType,
        actual: EntityType,
    },
    #[error("The item {0} did not exist when the write started.")]
    MissingEntity(EntityId),
    #[error("The item {0} already exists.")]
    EntityExists(EntityId),
    #[error("A change that creates an item cannot apply to the existing item {0}.")]
    CreateOnExistingItem(EntityId),
    #[error(
        "The change {} needs an item to apply to, but it has none. A change that creates an item must come first.",
        .0.as_str()
    )]
    ChangeWithoutItem(OpKind),
    #[error("Trail cannot add merge changes outside a merge.")]
    MergeAppend,
    #[error("Trail cannot write the new change.")]
    Encode(#[from] trail_op::Error),
    #[error(
        "Trail data is damaged: the node {0} of a history index holds both history parts and index trees."
    )]
    MixedNode(String),
    #[error(transparent)]
    Backend(Box<dyn StdError + Send + Sync>),
    #[error("The Git ref {name} changed while Trail was writing. Run your command again.")]
    RefMoved {
        name: StoreRef,
        expected: Option<String>,
        actual: Option<String>,
    },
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
