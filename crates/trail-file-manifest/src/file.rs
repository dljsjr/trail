use std::path::{Path, PathBuf};

use crate::{
    Error, Hash, Manifest,
    codec::{self, Decoded},
};

/// The place of one working tree's manifest.
pub struct ManifestFile {
    path: PathBuf,
}

impl ManifestFile {
    /// `<git common dir>/trail/files/<16 hex of BLAKE3 of the working tree
    /// path>` (SDD 7).
    pub fn for_working_tree(common_dir: &Path, work_tree: &Path) -> Self {
        let hash = Hash::of(work_tree.as_os_str().as_encoded_bytes()).to_string();
        ManifestFile {
            path: common_dir.join("trail/files").join(&hash[..16]),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `None` when there is no manifest that gives a base: none was written
    /// yet, or the file can't be read as one.
    pub fn load(&self) -> Result<Option<Manifest>, Error> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(self.io(source)),
        };
        match codec::decode(&bytes) {
            Decoded::Manifest(manifest) => Ok(Some(manifest)),
            Decoded::Unreadable => Ok(None),
            Decoded::Newer(version) => Err(Error::NewerManifest {
                path: self.path.clone(),
                version,
            }),
        }
    }

    pub fn save(&self, manifest: &Manifest) -> Result<(), Error> {
        let bytes = codec::encode(manifest).map_err(|source| Error::Encode {
            path: self.path.clone(),
            source,
        })?;
        Ok(trail_atomic_write::write(&self.path, &bytes)?)
    }

    pub fn remove(&self) -> Result<(), Error> {
        match std::fs::remove_file(&self.path) {
            Err(source) if source.kind() != std::io::ErrorKind::NotFound => Err(self.io(source)),
            _ => Ok(()),
        }
    }

    fn io(&self, source: std::io::Error) -> Error {
        Error::Io {
            path: self.path.clone(),
            source,
        }
    }
}
