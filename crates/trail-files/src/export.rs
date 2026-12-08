use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

use trail_commands::ExportDocument;

#[derive(Debug, thiserror::Error)]
#[error("Couldn't write the Markdown export: {path}")]
pub struct ExportError {
    path: PathBuf,
    #[source]
    source: std::io::Error,
}

pub fn export_tasks(directory: &Path, documents: &[ExportDocument]) -> Result<(), ExportError> {
    let write_error = |path: &Path, source| ExportError {
        path: path.to_owned(),
        source,
    };
    fs::create_dir(directory).map_err(|source| write_error(directory, source))?;
    for document in documents {
        let path = directory.join(document.filename());
        File::create_new(&path)
            .and_then(|mut file| file.write_all(document.text().as_bytes()))
            .map_err(|source| write_error(&path, source))?;
    }
    Ok(())
}
