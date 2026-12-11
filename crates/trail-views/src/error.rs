use trail_id::EntityId;
use trail_recovery::{Recover, Recovery};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Store(#[from] trail_store::Error),
    #[error(transparent)]
    Entity(#[from] trail_entity::Error),
    #[error(transparent)]
    Resolve(#[from] trail_keys::ResolveError),
    #[error(transparent)]
    Cache(#[from] trail_cache::Error),
    #[error(transparent)]
    CacheDoubt(#[from] trail_cache::Doubt),
    #[error("Couldn't give task {0} a key")]
    Unnamed(EntityId),
    #[error("Couldn't find the history of task {0}, which Trail's local index had found")]
    MissingIndexedTask(EntityId),
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::Store(error) => error.recovery(),
            Self::Entity(error) => error.recovery(),
            Self::Resolve(_) => None,
            Self::Cache(error) => error.recovery(),
            Self::CacheDoubt(_) | Self::Unnamed(_) | Self::MissingIndexedTask(_) => {
                Some(Recovery::Bug)
            }
        }
    }
}
