use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Cannot access the file: {path}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(transparent)]
    Save(#[from] trail_atomic_write::Error),
    #[error("Trail's record of the task files was written by a newer version of Trail: {path}")]
    NewerRecord { path: PathBuf, version: u64 },
    #[error("{path} is damaged. Save any edits to the task files, then delete it.")]
    Record {
        path: PathBuf,
        #[source]
        source: DecodeError,
    },
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    #[error("The file has no record header.")]
    NoHeader,
    #[error("The record is from a newer Trail (format {0}).")]
    NewerVersion(u64),
    #[error("The record is not in the form that Trail writes.")]
    NotCanonical(#[source] trail_jcs::Error),
    #[error("The record member `{0}` is missing or has the wrong form.")]
    Member(&'static str),
}
