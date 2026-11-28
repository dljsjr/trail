use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot access {path}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("cannot save the render record")]
    Save(#[from] trail_atomic_write::Error),
    #[error(
        "cannot use the render record {path}. Save any edits to the rendered files, then delete the record file to render them again."
    )]
    Record {
        path: PathBuf,
        #[source]
        source: DecodeError,
    },
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    #[error("it does not start with the render record header")]
    NoHeader,
    #[error("it was written by a newer version of Trail (record format {0})")]
    NewerVersion(u64),
    #[error("it is not the canonical JSON that Trail writes")]
    NotCanonical(#[source] trail_jcs::Error),
    #[error("its member `{0}` is missing or has the wrong form")]
    Member(&'static str),
}
