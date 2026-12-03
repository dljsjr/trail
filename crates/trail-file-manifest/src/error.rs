use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Couldn't access {path}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(transparent)]
    Save(#[from] trail_atomic_write::Error),
    #[error("Trail's record of the task files was written by a newer version of Trail: {path}")]
    NewerManifest { path: PathBuf, version: u64 },
    #[error("Trail's record of the task files is damaged: {path}")]
    InvalidManifest {
        path: PathBuf,
        #[source]
        source: DecodeError,
    },
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    #[error("The file has no header")]
    NoHeader,
    #[error("The record was written by a newer version of Trail (format {0})")]
    NewerVersion(u64),
    #[error("The record isn't in the form Trail writes")]
    NotCanonical(#[source] trail_jcs::Error),
    #[error("Key `{0}` in the record is missing or malformed")]
    Member(&'static str),
}
