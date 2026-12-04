use trail_id::EntityId;
use trail_recovery::{Recover, Recovery};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Store(#[from] trail_store::Error),
    #[error(transparent)]
    Entity(#[from] trail_entity::Error),
    #[error("Couldn't give task {0} a key")]
    Unnamed(EntityId),
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::Store(error) => error.recovery(),
            Self::Entity(error) => error.recovery(),
            Self::Unnamed(_) => Some(Recovery::Bug),
        }
    }
}
