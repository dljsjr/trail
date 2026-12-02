//! The render record of one working tree (SDD 7.4): the tips that its
//! rendered files were written from, an intent entry while a render is in
//! progress, and for each file what it looked like when it was written.

mod codec;
mod entry;
mod error;
mod file;
mod record;

pub use entry::{FileEntry, Hash};
pub use error::{DecodeError, Error};
pub use file::RecordFile;
pub use record::{FileBase, Held, Intent, PinState, Pinned, Record, Tips};
