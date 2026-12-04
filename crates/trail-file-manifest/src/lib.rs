//! The task-file manifest of a working tree (SDD 7.4): the tips the files were
//! written from, the intent for a write in progress, and a record of each
//! written file.

mod codec;
mod entry;
mod error;
mod file;
mod manifest;
mod path;

pub use entry::{FileEntry, Hash};
pub use error::Error;
pub use file::ManifestFile;
pub use manifest::{Manifest, WriteIntent};
pub use path::{InvalidTaskPath, TaskPath};
