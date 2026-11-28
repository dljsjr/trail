//! The operation envelope (storage spec 3.1) and verbatim records (3.3).

mod canonical_object;
mod encode;
mod error;
mod operation;
mod parse;
mod record;

pub use canonical_object::CanonicalObject;
pub use error::Error;
pub use operation::{EntityType, OpKind, Operation, Source};
pub use record::{Foreign, Form, Record};
