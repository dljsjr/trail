use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Trail cannot access this file: {path}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(transparent)]
    Save(#[from] trail_atomic_write::Error),
    #[error(
        "A newer version of Trail wrote the task file record {path} (record format {version}). Update Trail."
    )]
    NewerRecord { path: PathBuf, version: u64 },
    #[error(
        "Trail cannot use the task file record {path}. Save any edits that you made to the task files. Then delete the record file, and Trail writes the task files again."
    )]
    Record {
        path: PathBuf,
        #[source]
        source: DecodeError,
    },
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    #[error("The file does not start with the record header that Trail writes.")]
    NoHeader,
    #[error("A newer version of Trail wrote the record (record format {0}).")]
    NewerVersion(u64),
    #[error("The record is not in the exact form that Trail writes.")]
    NotCanonical(#[source] trail_jcs::Error),
    #[error("The member `{0}` of the record is missing or has the wrong form.")]
    Member(&'static str),
}
