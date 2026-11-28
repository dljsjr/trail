use trail_id::OpId;

/// A log that spec 7.2 requires a reader to reject.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("the log is empty")]
    Empty,
    #[error("the first operation, {0}, is not a create")]
    FirstNotCreate(OpId),
    #[error("operation {0} is a second create")]
    SecondCreate(OpId),
    #[error("operation {0} belongs to another entity")]
    OtherEntity(OpId),
    #[error("operation {0} has another type than the log")]
    OtherType(OpId),
    #[error("operation {0} occurs twice")]
    Duplicate(OpId),
    #[error("operation {operation} has an invalid payload")]
    InvalidPayload {
        operation: OpId,
        #[source]
        source: trail_payload::Error,
    },
    #[error("operation {0} names a part of another entity")]
    TargetsOtherEntity(OpId),
    #[error("operation {operation} resolves {resolved}, which is not a conflict of the log")]
    ResolvesNoConflict { operation: OpId, resolved: OpId },
    #[error("conflict {conflict} names {named}, which is not an operation of the log")]
    NamesUnknownOperation { conflict: OpId, named: OpId },
}
