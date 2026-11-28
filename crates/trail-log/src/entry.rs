use trail_op::{Form, Operation, Record};
use trail_payload::Payload;

/// One operation of a log, with its payload decoded when this reader
/// understands the whole operation (storage spec 15.2).
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub(crate) record: Record,
    pub(crate) payload: Option<Payload>,
}

impl Entry {
    pub fn record(&self) -> &Record {
        &self.record
    }

    /// The operation and its payload, or `None` for an operation that this
    /// reader keeps but does not apply.
    pub fn understood(&self) -> Option<(&Operation, &Payload)> {
        let Form::Understood(operation) = self.record.form() else {
            return None;
        };
        self.payload.as_ref().map(|payload| (operation, payload))
    }
}
