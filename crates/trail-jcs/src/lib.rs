//! I-JSON values, and their serialization by the JSON Canonicalization
//! Scheme, RFC 8785 (storage spec 3.2).

mod depth;
mod error;
mod parse;
mod serialize;
mod value;

pub use depth::MAX_DEPTH;
pub use error::Error;
pub use parse::{parse, parse_canonical, present};
pub use serialize::{canonicalize, canonicalize_object};
pub use value::{Number, Object, Value};
