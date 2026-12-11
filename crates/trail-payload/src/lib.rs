//! The generic payloads of operations.

mod decode;
mod encode;
mod error;
mod names;
mod part;
mod payload;

pub use decode::{decode, decode_create, decode_task_create};
pub use encode::{
    encode_assignment, encode_concurrent_conflict, encode_create, encode_relation, encode_resolve,
    encode_set_body, encode_set_field, encode_unset_field,
};
pub use error::Error;
#[doc(hidden)]
pub use names::FieldNameLiteral;
pub use names::{FieldName, InvalidFieldName, RelationType};
pub use part::InvalidPart;
pub use payload::{
    Assignment, AssignmentRef, Conflict, ConflictPart, Create, Part, PartValue, PartValueRef,
    Payload, Placement, Relation, Resolve, Target, TaskLocation,
};
#[doc(hidden)]
pub use trail_name_grammar::LiteralIdent;
