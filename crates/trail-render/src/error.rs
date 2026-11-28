use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path} was changed by hand. Undo the change or delete the file to render it again.")]
    HandEdited { path: PathBuf },
    #[error(transparent)]
    Record(#[from] trail_render_record::Error),
    #[error(transparent)]
    Write(#[from] trail_atomic_write::Error),
    #[error("cannot render the page of {entity}")]
    Page {
        entity: trail_id::EntityId,
        #[source]
        source: trail_page::Error,
    },
    #[error("cannot remove {path}")]
    Remove {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("cannot use the system clock")]
    Clock(#[from] std::time::SystemTimeError),
}
