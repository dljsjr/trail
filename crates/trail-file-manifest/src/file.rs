use std::path::{Path, PathBuf};

use crate::{DecodeError, Error, Hash, Manifest};

/// The place of one working tree's manifest.
pub struct ManifestFile {
    path: PathBuf,
}

impl ManifestFile {
    /// `<git common dir>/trail/render/<16 hex of BLAKE3 of the working tree
    /// path>` (SDD 7).
    pub fn for_working_tree(common_dir: &Path, work_tree: &Path) -> Self {
        let hash = Hash::of(work_tree.as_os_str().as_encoded_bytes()).to_string();
        ManifestFile {
            path: common_dir.join("trail/render").join(&hash[..16]),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `None` when there is no manifest yet.
    pub fn load(&self) -> Result<Option<Manifest>, Error> {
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
        let path = self.path.clone();
        Manifest::decode(&bytes)
            .map(Some)
            .map_err(|source| match source {
                DecodeError::NewerVersion(version) => Error::NewerManifest { path, version },
                source => Error::InvalidManifest { path, source },
            })
    }

    pub fn save(&self, record: &Manifest) -> Result<(), Error> {
        Ok(trail_atomic_write::write(&self.path, &record.encode())?)
    }
}
