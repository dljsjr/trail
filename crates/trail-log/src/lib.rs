//! Log order, validity, and Lamport times (storage spec 7.1 to 7.3).

mod conflict;
mod entry;
mod error;
mod log;

pub use conflict::{ConflictValues, ObservedConflict, Values};
pub use entry::Entry;
pub use error::Error;
pub use log::{Log, check_record_location};
