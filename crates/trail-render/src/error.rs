use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(
        "The task file {path} was changed by hand, so Trail did not run this command. Undo the change, or delete the file so that Trail writes it again."
    )]
    HandEdited { path: PathBuf },
    #[error(transparent)]
    Record(#[from] trail_render_record::Error),
    #[error(transparent)]
    Write(#[from] trail_atomic_write::Error),
    #[error("Trail cannot write the task file for this item: {entity}")]
    Page {
        entity: trail_id::EntityId,
        #[source]
        source: trail_page::Error,
    },
    #[error("Trail cannot remove this file: {path}")]
    Remove {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("Trail cannot read the system clock.")]
    Clock(#[from] std::time::SystemTimeError),
}
