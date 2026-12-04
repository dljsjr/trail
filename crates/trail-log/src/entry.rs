use trail_op::Record;
use trail_payload::Payload;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub(crate) record: Record,
    pub(crate) payload: Payload,
}

impl Entry {
    pub fn record(&self) -> &Record {
        &self.record
    }

    pub fn payload(&self) -> &Payload {
        &self.payload
    }
}
