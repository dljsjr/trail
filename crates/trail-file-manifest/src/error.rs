use std::path::PathBuf;

use trail_recovery::{Recover, Recovery};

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
    #[error("Couldn't write {path}")]
    Encode {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("Trail's record of the task files was written by a newer version of Trail: {path}")]
    NewerManifest { path: PathBuf, version: u64 },
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::NewerManifest { .. } => Some(Recovery::UpdateTrail),
            Self::Io { .. } | Self::Save(_) | Self::Encode { .. } => None,
        }
    }
}
