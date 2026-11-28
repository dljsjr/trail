use std::{error::Error as StdError, fmt::Display};

use trail_backend::{Backend, CommitMeta, Swap};
use trail_config::{Config, MinKeyLength};
use trail_layout::StoreRef;
use trail_op::Record;

mod shared;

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
    #[error("{0} is missing; initialize or join a Trail store first")]
    MissingConfig(StoreRef),
    #[error("{0} is already initialized")]
    AlreadyInitialized(StoreRef),
    #[error("cannot initialize a store: entity refs exist without shared config ({0})")]
    OrphanedRefs(String),
    #[error("config commit {0} has parents")]
    ConfigParents(String),
    #[error("config commit {commit} must contain only the regular file config.json")]
    ConfigTree { commit: String },
    #[error("config commit {commit} has invalid shared configuration")]
    ConfigBytes {
        commit: String,
        #[source]
        source: trail_config::Error,
    },
    #[error("cannot access the Trail repository")]
    Backend(#[source] Box<dyn StdError + Send + Sync>),
    #[error("{name} moved during the transaction (expected {expected:?}, found {actual:?})")]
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
