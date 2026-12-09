use trail_id::OpId;
use trail_op::RecordOrderError;

/// Why a reader must reject a log.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    RecordOrder(#[from] RecordOrderError),
    #[error("The first change, {0}, doesn't create the item")]
    FirstNotCreate(OpId),
    #[error("Change {0} creates the item a second time")]
    SecondCreate(OpId),
    #[error("Change {0} doesn't follow the existing history")]
    NotAfterLog(OpId),
    #[error("Change {0} belongs to another item")]
    OtherEntity(OpId),
    #[error("Change {0} is for another kind of item")]
    OtherType(OpId),
    #[error("Change {operation} has invalid data")]
    InvalidPayload {
        operation: OpId,
        #[source]
        source: trail_payload::Error,
    },
    #[error("Change {operation} resolves {resolved}, which isn't a conflict")]
    ResolvesNoConflict { operation: OpId, resolved: OpId },
    #[error("Conflict {conflict} names an unknown change, {named}")]
    NamesUnknownOperation { conflict: OpId, named: OpId },
    #[error("Change {named} doesn't set the part named by conflict {conflict}")]
    DoesNotSetConflictPart { conflict: OpId, named: OpId },
    #[error("Conflict {0} has fewer than two sides that differ from its base")]
    TooFewConflictSides(OpId),
    #[error("Couldn't read a value named by conflict {conflict}")]
    ConflictValue {
        conflict: OpId,
        #[source]
        source: trail_jcs::Error,
    },
}
