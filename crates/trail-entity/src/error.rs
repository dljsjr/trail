use trail_id::EntityId;
use trail_recovery::{Recover, Recovery};
use trail_schema::LogError;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Trail data is damaged: the history of item {entity} isn't valid")]
    Log {
        entity: EntityId,
        #[source]
        source: LogError,
    },
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        None
    }
}
