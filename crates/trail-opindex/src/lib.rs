//! The operation index (SDD 7.3): which commits introduced each operation
//! (storage spec 12.1), and the causal order that follows from them (12.2).

mod causality;
mod error;
mod graph;
mod index;

pub use causality::{Causality, NotIntroduced};
pub use error::Error;
pub use index::{History, OpIndex};
