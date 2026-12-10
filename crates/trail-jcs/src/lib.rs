//! I-JSON values, and their serialization by the JSON Canonicalization
//! Scheme, RFC 8785.

mod canonical;
mod depth;
mod error;
mod integer;
mod parse;
mod serialize;
mod value;
mod wire;

pub use depth::MAX_DEPTH;
pub use error::Error;
pub use integer::{InvalidSpecInt, SpecInt};
pub use parse::{parse, parse_canonical, present};
pub use serialize::{canonical_string, canonical_text, canonicalize, canonicalize_object};
pub use value::{Number, Object, Value};
