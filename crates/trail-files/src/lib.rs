//! Task files in the working tree (storage spec 13.1, SDD 4.6).

mod conflicts;
mod directory;
mod error;
mod format;

pub use directory::TaskDirectory;
pub use error::Error;
