//! The operation index: which commits introduced each operation, meaning that
//! their tree holds it and no parent's tree does, and the causal order that
//! follows from them.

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
