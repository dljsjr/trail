use trail_id::OpId;

/// A log that spec 7.2 requires a reader to reject.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("The history is empty.")]
    Empty,
    #[error("The first change, {0}, does not create the item.")]
    FirstNotCreate(OpId),
    #[error("The change {0} creates the item a second time.")]
    SecondCreate(OpId),
    #[error("The change {0} belongs to another item.")]
    OtherEntity(OpId),
    #[error("The change {0} is for a different kind of item than the rest of the history.")]
    OtherType(OpId),
    #[error("The change {0} appears twice.")]
    Duplicate(OpId),
    #[error("The data of the change {operation} is not valid.")]
    InvalidPayload {
        operation: OpId,
        #[source]
        source: trail_payload::Error,
    },
    #[error(
        "The change {operation} resolves {resolved}, but {resolved} is not a conflict in this history."
    )]
    ResolvesNoConflict { operation: OpId, resolved: OpId },
    #[error(
        "The conflict {conflict} names the change {named}, but this history has no such change."
    )]
    NamesUnknownOperation { conflict: OpId, named: OpId },
}
