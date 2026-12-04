use std::fmt;

use trail_id::EntityId;
use trail_payload::FieldName;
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
    /// The schema accepted a history whose values don't have their types.
    #[error("Couldn't read the {value} of item {entity}")]
    Unreadable { entity: EntityId, value: Unreadable },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unreadable {
    Field(FieldName),
    Placement,
    Times,
}

impl fmt::Display for Unreadable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Field(field) => write!(f, "field `{field}`"),
            Self::Placement => f.write_str("placement"),
            Self::Times => f.write_str("times"),
        }
    }
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::Log { .. } => None,
            Self::Unreadable { .. } => Some(Recovery::Bug),
        }
    }
}
