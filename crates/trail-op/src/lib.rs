//! The operation envelope (storage spec 3.1) and verbatim records (3.3).

mod canonical_object;
mod encode;
mod error;
mod operation;
mod parse;
mod record;
mod timestamp;

pub use canonical_object::CanonicalObject;
pub use error::{Error, NewerData};
pub use operation::{
    Author, EntityType, OpKind, Operation, OperationData, Origin, Source, Subject,
};
pub use record::Record;
pub use timestamp::{InvalidTimestamp, Timestamp};
pub use trail_jcs::{InvalidSpecInt, SpecInt};
