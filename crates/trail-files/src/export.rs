use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

use trail_views::{TaskView, task_markdown};

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("Couldn't write the Markdown export at {path}")]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("Couldn't render Markdown for task `{key}`")]
    Format {
        key: String,
        #[source]
        source: trail_file_format::Error,
    },
}

pub fn export_tasks(directory: &Path, tasks: &[TaskView]) -> Result<(), ExportError> {
    let write_error = |path: &Path, source| ExportError::Write {
        path: path.to_owned(),
        source,
    };
    fs::create_dir(directory).map_err(|source| write_error(directory, source))?;
    for task in tasks {
        let text = task_markdown(task).map_err(|source| ExportError::Format {
            key: task.key.clone(),
            source,
        })?;
        let path = directory.join(format!("{}.md", task.key));
        File::create_new(&path)
            .and_then(|mut file| file.write_all(text.as_bytes()))
            .map_err(|source| write_error(&path, source))?;
    }
    Ok(())
}
