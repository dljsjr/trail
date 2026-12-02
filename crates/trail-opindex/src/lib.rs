//! The operation index (SDD 7.3): which commits introduced each operation
//! (storage spec 12.1), and the causal order that follows from them (12.2).

mod causality;
mod file;
mod graph;
mod index;
mod recorder;

pub use causality::{Causality, NotIntroduced};
pub use file::SaveError;
pub use index::{History, OpIndex};
pub use recorder::Recorder;
