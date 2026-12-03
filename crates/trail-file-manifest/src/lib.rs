//! The task-file manifest of a working tree (SDD 7.4): the tips the files were
//! written from, the intent for a write in progress, and a record of each
//! written file.

mod codec;
mod entry;
mod error;
mod file;
mod manifest;

pub use entry::{FileEntry, Hash};
pub use error::{DecodeError, Error};
pub use file::ManifestFile;
pub use manifest::{FileBase, Held, Manifest, PinState, Pinned, Tips, WriteIntent};
