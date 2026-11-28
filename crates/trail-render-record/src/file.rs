use std::path::{Path, PathBuf};

use crate::{Error, Hash, Record};

/// The place of one working tree's record.
pub struct RecordFile {
    path: PathBuf,
}

impl RecordFile {
    /// `<git common dir>/trail/render/<16 hex of BLAKE3 of the working tree
    /// path>` (SDD 7).
    pub fn for_working_tree(common_dir: &Path, work_tree: &Path) -> Self {
        let hash = Hash::of(work_tree.as_os_str().as_encoded_bytes()).to_string();
        RecordFile {
            path: common_dir.join("trail/render").join(&hash[..16]),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `None` when nothing was rendered yet.
    pub fn load(&self) -> Result<Option<Record>, Error> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(Error::Io {
                    path: self.path.clone(),
                    source,
                });
            }
        };
        Record::decode(&bytes)
            .map(Some)
            .map_err(|source| Error::Record {
                path: self.path.clone(),
                source,
            })
    }

    pub fn save(&self, record: &Record) -> Result<(), Error> {
        Ok(trail_atomic_write::write(&self.path, &record.encode())?)
    }
}
