//! The generic payloads of operations (storage spec 4) and which of them this
//! reader understands (15.2).

mod decode;
mod encode;
mod error;
mod members;
mod names;
mod part;
mod payload;

pub use decode::decode;
pub use encode::{
    encode_concurrent_conflict, encode_create, encode_relation, encode_resolve, encode_set_body,
    encode_set_field,
};
pub use error::Error;
pub use names::{FieldName, InvalidFieldName, RelationType};
pub use part::InvalidPart;
pub use payload::{
    Assignment, Conflict, ConflictKind, Create, Decoded, Part, PartValue, Payload, Placement,
    Relation, Resolution, Resolve, Target,
};
