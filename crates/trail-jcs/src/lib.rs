//! I-JSON values, and their serialization by the JSON Canonicalization
//! Scheme, RFC 8785 (storage spec 3.2).

mod error;
mod parse;
mod serialize;
mod value;

pub use error::Error;
pub use parse::{parse, parse_canonical};
pub use serialize::canonicalize;
pub use value::{Number, Object, Value};
