//! Chunk boundaries and names (storage spec 8.2, 8.3).

use std::{fmt, str::FromStr};

use trail_id::OpId;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ChunkName(String);

impl ChunkName {
    pub fn new(lamport: u64, id: OpId) -> Self {
        let time = trail_base32::encode_u64(lamport);
        let prefix = trail_base32::encode(&id.as_bytes()[..10]);
        Self(format!("{time}-{prefix}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ChunkName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    #[error("The name of a history part has no separator.")]
    Separator,
    #[error("The counter in the name of a history part is not valid.")]
    Lamport(#[source] trail_base32::DecodeError),
    #[error("The ID prefix in the name of a history part is not valid.")]
    Prefix(#[source] trail_base32::DecodeError),
}

impl FromStr for ChunkName {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (time, prefix) = text.split_once('-').ok_or(NameError::Separator)?;
        trail_base32::decode_u64(time).map_err(NameError::Lamport)?;
        trail_base32::decode::<10>(prefix).map_err(NameError::Prefix)?;
        Ok(Self(text.to_owned()))
    }
}

const MIN_BYTES: usize = 8_192;
const MAX_BYTES: usize = 65_536;

/// `size` counts the chunk's bytes after adding the record of `id`.
pub fn ends_after(id: OpId, size: usize) -> bool {
    if size < MIN_BYTES {
        return false;
    }
    if size >= MAX_BYTES {
        return true;
    }

    let draw = u32::from_be_bytes(id.as_bytes()[..4].try_into().expect("four bytes"));
    let threshold = ((size - MIN_BYTES) as u64 * (1 << 32)) / (MAX_BYTES - MIN_BYTES) as u64;
    u64::from(draw) < threshold
}
