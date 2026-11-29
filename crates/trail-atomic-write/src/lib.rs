//! Writing a file whole by a temporary file in the same directory and a
//! rename, so a reader sees the old bytes or the new bytes and never a mix.
//! The write is not synced: the callers' files are rebuildable or detectable
//! (SDD 8.2).

use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
#[error("Trail cannot write this file: {path}")]
pub struct Error {
    path: PathBuf,
    #[source]
    source: std::io::Error,
}

/// Replaces the file at `path` with `bytes`, creating its directory if it is
/// missing.
pub fn write(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    write_through_temporary(path, bytes).map_err(|source| Error {
        path: path.to_owned(),
        source,
    })
}

fn write_through_temporary(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let name = path.file_name().expect("a file path has a file name");
    let mut temporary_name = std::ffi::OsString::from(".");
    temporary_name.push(name);
    temporary_name.push(".tmp");
    let temporary = path.with_file_name(temporary_name);
    if let Some(directory) = path.parent() {
        std::fs::create_dir_all(directory)?;
    }
    std::fs::write(&temporary, bytes)?;
    std::fs::rename(&temporary, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temporary);
    })
}
