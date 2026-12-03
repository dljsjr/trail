//! Writing a file whole by a temporary file in the same directory and a
//! rename, so a reader sees the old bytes or the new bytes and never a mix.
//! The write is not synced: the callers' files are rebuildable or detectable
//! (SDD 8.2).

use std::fs::Permissions;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
#[error("Couldn't write {path}")]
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
    let directory = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(directory)?;
    // A temporary file is private by default; the written file must get the
    // permissions of any new file, which the umask restricts.
    let mut temporary = tempfile::Builder::new()
        .permissions(Permissions::from_mode(0o666))
        .tempfile_in(directory)?;
    temporary.write_all(bytes)?;
    temporary.persist(path)?;
    Ok(())
}
