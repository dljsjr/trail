//! Writing a file whole by a temporary file in the same directory and a
//! rename, so a reader sees the old bytes or the new bytes and never a mix.
//! The write is not synced: the callers' files are rebuildable or detectable.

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

/// Replaces the named file in `directory`, creating the directory if missing.
pub fn write(directory: &Path, name: &str, bytes: &[u8]) -> Result<(), Error> {
    publish(directory, name, bytes, Publication::Replace)
}

/// Creates the named file without replacing an existing entry.
pub fn create(directory: &Path, name: &str, bytes: &[u8]) -> Result<(), Error> {
    publish(directory, name, bytes, Publication::Create)
}

enum Publication {
    Replace,
    Create,
}

fn publish(
    directory: &Path,
    name: &str,
    bytes: &[u8],
    publication: Publication,
) -> Result<(), Error> {
    let path = directory.join(name);
    write_through_temporary(directory, &path, bytes, publication)
        .map_err(|source| Error { path, source })
}

fn write_through_temporary(
    directory: &Path,
    path: &Path,
    bytes: &[u8],
    publication: Publication,
) -> std::io::Result<()> {
    std::fs::create_dir_all(directory)?;
    // A temporary file is private by default; the written file must get the
    // permissions of any new file, which the umask restricts.
    let mut temporary = tempfile::Builder::new()
        .permissions(Permissions::from_mode(0o666))
        .tempfile_in(directory)?;
    temporary.write_all(bytes)?;
    match publication {
        Publication::Replace => temporary.persist(path)?,
        Publication::Create => temporary.persist_noclobber(path)?,
    };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_first_write_refuses_a_file_that_appeared_in_the_meantime() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("SKILL.md");
        std::fs::write(&path, b"A skill installed by another writer\n").unwrap();

        let result = create(directory.path(), "SKILL.md", b"Trail's skill\n");

        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"A skill installed by another writer\n"
        );
        assert!(result.is_err());
        assert_eq!(directory.path().read_dir().unwrap().count(), 1);
    }
}
