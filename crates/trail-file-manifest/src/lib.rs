//! The task-file manifest of a working tree: the tip the files were written
//! from, what a write in progress is about to leave, and a record of each
//! written file. Without it, a hand edit can't be told from a stale file.

mod codec;
mod entry;
mod error;
mod file;
mod manifest;
mod path;

pub use entry::{FileEntry, Hash};
pub use error::Error;
pub use file::ManifestFile;
pub use manifest::{Intended, Manifest};
pub use path::{InvalidTaskPath, TaskPath};
