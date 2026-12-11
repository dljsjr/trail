//! The operation envelope, and records whose bytes are kept as read, so that no
//! copy can change an operation or its id.

mod canonical_object;
mod encode;
mod error;
mod operation;
mod ordered;
mod parse;
mod provenance;
mod record;
mod timestamp;

pub use canonical_object::CanonicalObject;
pub use error::{Error, NewerData};
pub use operation::{
    Author, ChangeKind, EntityType, OpKind, Operation, OperationData, Origin, Revision, Source,
    Subject,
};
pub use ordered::{OrderedRecords, RecordOrderError};
pub use provenance::{ImportPath, ImportProvenance};
pub use record::Record;
pub use timestamp::{InvalidTimestamp, Timestamp};
pub use trail_jcs::{InvalidSpecInt, SpecInt};
