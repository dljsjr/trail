// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::panic, clippy::unwrap_used)]

mod canonical_records;
mod canonicalize;
mod corpus;
mod depth;
mod messages;
mod numbers;
mod object;
mod parse;
mod properties;
mod serde;
