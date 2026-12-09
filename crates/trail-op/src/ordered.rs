use nonempty::NonEmpty;
use trail_id::OpId;

use crate::Record;

/// A nonempty list in strict log order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderedRecords(NonEmpty<Record>);

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum RecordOrderError {
    #[error("The history is empty")]
    Empty,
    #[error("Change {0} appears twice")]
    Duplicate(OpId),
}

impl OrderedRecords {
    /// Orders arbitrary records by time, then ID, and rejects duplicates.
    pub fn new(records: impl IntoIterator<Item = Record>) -> Result<Self, RecordOrderError> {
        let mut records: Vec<_> = records.into_iter().collect();
        records.sort_unstable_by_key(Record::log_order);
        if let Some([first, _]) = records.array_windows().find(|[a, b]| a.id() == b.id()) {
            return Err(RecordOrderError::Duplicate(first.id()));
        }
        NonEmpty::from_vec(records)
            .map(Self)
            .ok_or(RecordOrderError::Empty)
    }

    pub fn first(&self) -> &Record {
        &self.0.head
    }

    pub fn last(&self) -> &Record {
        self.0.last()
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &Record> {
        self.0.iter()
    }

    pub fn into_parts(self) -> (Record, Vec<Record>) {
        self.0.into()
    }

    pub fn into_vec(self) -> Vec<Record> {
        self.0.into()
    }
}

impl IntoIterator for OrderedRecords {
    type Item = Record;
    type IntoIter = <NonEmpty<Record> as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}
