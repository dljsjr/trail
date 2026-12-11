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
    #[error("No project has the key `{0}`")]
    ProjectNotFound(trail_keys::ProjectKey),
    #[error("More than one project has the key `{0}`")]
    AmbiguousProject(trail_keys::ProjectKey),
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::Store(error) => error.recovery(),
            Self::Entity(error) => error.recovery(),
            Self::Resolve(_) | Self::ProjectNotFound(_) | Self::AmbiguousProject(_) => None,
            Self::Cache(error) => error.recovery(),
            Self::CacheDoubt(_) => Some(Recovery::Bug),
        }
    }
}
