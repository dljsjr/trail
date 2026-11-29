use trail_id::OpId;

/// A log that spec 7.2 requires a reader to reject.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("The history is empty.")]
    Empty,
    #[error("The first change {0} does not create the item.")]
    FirstNotCreate(OpId),
    #[error("The change {0} creates the item again.")]
    SecondCreate(OpId),
    #[error("The change {0} belongs to another item.")]
    OtherEntity(OpId),
    #[error("The change {0} is for another kind of item.")]
    OtherType(OpId),
    #[error("The change {0} appears twice.")]
    Duplicate(OpId),
    #[error("The change {operation} has invalid data.")]
    InvalidPayload {
        operation: OpId,
        #[source]
        source: trail_payload::Error,
    },
    #[error("The change {operation} resolves {resolved}, which is not a conflict.")]
    ResolvesNoConflict { operation: OpId, resolved: OpId },
    #[error("The conflict {conflict} names the unknown change {named}.")]
    NamesUnknownOperation { conflict: OpId, named: OpId },
}
