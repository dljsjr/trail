use std::path::PathBuf;

use trail_recovery::{Recover, Recovery};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Manifest(#[from] trail_file_manifest::Error),
    #[error(transparent)]
    Write(#[from] trail_atomic_write::Error),
    #[error("Couldn't write the task file for {entity}")]
    Format {
        entity: trail_id::EntityId,
        #[source]
        source: trail_file_format::Error,
    },
    #[error("Couldn't remove an old task file: {path}")]
    Remove {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("Couldn't save a copy of a rejected task file: {path}")]
    SetAside {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(transparent)]
    Path(#[from] trail_file_manifest::InvalidTaskPath),
    #[error("Task files can't be reached through a symbolic link: {0}")]
    Link(PathBuf),
    #[error("Couldn't write imported task files because this path is occupied: {0}")]
    OccupiedImport(PathBuf),
    #[error("Couldn't read the system clock")]
    Clock(#[from] std::time::SystemTimeError),
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::Manifest(error) => error.recovery(),
            Self::Write(_)
            | Self::Format { .. }
            | Self::Remove { .. }
            | Self::SetAside { .. }
            | Self::Path(_)
            | Self::Link(_)
            | Self::OccupiedImport(_)
            | Self::Clock(_) => None,
        }
    }
}
