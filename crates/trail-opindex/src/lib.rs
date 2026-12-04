//! The operation index (SDD 7.3): which commits introduced each operation
//! (storage spec 12.1), and the causal order that follows from them (12.2).

mod file;
mod graph;
mod index;
mod recorder;

pub use file::SaveError;
pub use index::{History, OpIndex};
pub use recorder::Recorder;

use trail_id::EntityId;
use trail_object_id::ObjectId;
use trail_recovery::{Recover, Recovery};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Store(#[from] trail_store::Error),
    #[error("Trail data is damaged: the history of item {entity} in commit {commit} isn't valid")]
    Location {
        entity: EntityId,
        commit: ObjectId,
        #[source]
        source: Box<trail_log::Error>,
    },
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::Store(error) => error.recovery(),
            Self::Location { .. } => None,
        }
    }
}
