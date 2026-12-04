use std::fmt;
use std::path::Path;
use std::str::FromStr;
use std::time::UNIX_EPOCH;

use trail_id::EntityId;

use crate::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hash(blake3::Hash);

impl Hash {
    pub fn of(bytes: &[u8]) -> Self {
        Hash(blake3::hash(bytes))
    }

    /// The hash of the bytes at `path`, or `None` if there is no file.
    pub fn of_file(path: &Path) -> Result<Option<Self>, Error> {
        match std::fs::read(path) {
            Ok(bytes) => Ok(Some(Hash::of(&bytes))),
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(Error::Io {
                path: path.to_owned(),
                source,
            }),
        }
    }
}

impl fmt::Display for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.to_hex())
    }
}

impl FromStr for Hash {
    type Err = blake3::HexError;

    fn from_str(text: &str) -> Result<Self, blake3::HexError> {
        blake3::Hash::from_hex(text).map(Hash)
    }
}

/// The size, timestamp, and hash of a written task file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub entity: EntityId,
    pub hash: Hash,
    pub size: u64,
    pub mtime_ns: u128,
    /// The file's modification time is too close to the time of the record
    /// for the size and the time to show that the file is unchanged.
    pub racy: bool,
}

/// How close to the record's time a file's time must be for the file to count
/// as possibly changed again within the same tick of the file system clock.
const RACY_WINDOW_NS: u128 = 3_000_000_000;

impl FileEntry {
    /// The entry of the file at `path`, which holds the bytes that hash to
    /// `hash`, written before `now_ns` (nanoseconds since the Unix epoch).
    pub fn of_file(entity: EntityId, hash: Hash, path: &Path, now_ns: u128) -> Result<Self, Error> {
        let (size, mtime_ns) = stat(path)?.ok_or_else(|| Error::Io {
            path: path.to_owned(),
            source: std::io::ErrorKind::NotFound.into(),
        })?;
        Ok(FileEntry {
            entity,
            hash,
            size,
            mtime_ns,
            racy: false,
        }
        .refreshed(now_ns))
    }

    /// The entry as of a record written at `now_ns`.
    pub fn refreshed(self, now_ns: u128) -> Self {
        FileEntry {
            racy: now_ns < self.mtime_ns + RACY_WINDOW_NS,
            ..self
        }
    }

    /// Whether the size and time of the file at `path` show that it still holds
    /// what the entry records, which they can't do for a racy entry. A scan
    /// trusts this; nothing that destroys the file does.
    pub fn matches_stat(&self, path: &Path) -> Result<bool, Error> {
        Ok(!self.racy && stat(path)? == Some((self.size, self.mtime_ns)))
    }

    /// The hash of the bytes at `path` now, or `None` if there is no file. The
    /// file is read only when its size or time doesn't match the entry's.
    pub fn current_hash(&self, path: &Path) -> Result<Option<Hash>, Error> {
        if self.matches_stat(path)? {
            return Ok(Some(self.hash));
        }
        Hash::of_file(path)
    }
}

fn stat(path: &Path) -> Result<Option<(u64, u128)>, Error> {
    let io_error = |source| Error::Io {
        path: path.to_owned(),
        source,
    };
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(io_error(source)),
    };
    let mtime_ns = metadata
        .modified()
        .map_err(io_error)?
        .duration_since(UNIX_EPOCH)
        .map_err(|before_epoch| io_error(std::io::Error::other(before_epoch)))?
        .as_nanos();
    Ok(Some((metadata.len(), mtime_ns)))
}
