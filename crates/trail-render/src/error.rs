use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("A task file was edited by hand: {path}")]
    HandEdited { path: PathBuf },
    #[error(transparent)]
    Record(#[from] trail_render_record::Error),
    #[error(transparent)]
    Write(#[from] trail_atomic_write::Error),
    #[error("Couldn't write the task file for {entity}")]
    Page {
        entity: trail_id::EntityId,
        #[source]
        source: trail_page::Error,
    },
    #[error("Couldn't remove an old task file: {path}")]
    Remove {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("Couldn't read the system clock")]
    Clock(#[from] std::time::SystemTimeError),
}
