//! Chunk boundaries and names. A boundary depends only on the records, and the
//! order of names is log order.

use std::{cmp::Ordering, fmt, str::FromStr};

use trail_id::OpId;

#[derive(Clone, Debug)]
pub struct ChunkName {
    key: Start,
    text: Box<str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Start {
    lamport: u64,
    prefix: [u8; 10],
}

impl ChunkName {
    pub fn new(lamport: u64, id: OpId) -> Self {
        let prefix = std::array::from_fn(|index| id.as_bytes()[index]);
        let key = Start { lamport, prefix };
        let mut text = String::with_capacity(30);
        trail_base32::encode_u64_append(lamport, &mut text);
        text.push('-');
        trail_base32::encode_append(&prefix, &mut text);
        Self {
            key,
            text: text.into_boxed_str(),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl PartialEq for ChunkName {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl Eq for ChunkName {}

impl Ord for ChunkName {
    fn cmp(&self, other: &Self) -> Ordering {
        // The fixed-width text sorts in this same order.
        self.key.cmp(&other.key)
    }
}

impl PartialOrd for ChunkName {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for ChunkName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    #[error("The history part name has no `-` separator")]
    Separator,
    #[error("The counter in the history part name isn't valid")]
    Lamport(#[source] trail_base32::DecodeError),
    #[error("The ID prefix in the history part name isn't valid")]
    Prefix(#[source] trail_base32::DecodeError),
}

impl FromStr for ChunkName {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (time, prefix) = text.split_once('-').ok_or(NameError::Separator)?;
        let key = Start {
            lamport: trail_base32::decode_u64(time).map_err(NameError::Lamport)?,
            prefix: trail_base32::decode(prefix).map_err(NameError::Prefix)?,
        };
        Ok(Self {
            key,
            text: text.into(),
        })
    }
}

const MIN_BYTES: usize = 8_192;
const MAX_BYTES: usize = 65_536;

/// `size` counts the chunk's bytes after adding the record of `id`.
pub(crate) fn ends_after(id: OpId, size: usize) -> bool {
    if size < MIN_BYTES {
        return false;
    }
    if size >= MAX_BYTES {
        return true;
    }

    let [a, b, c, d, ..] = *id.as_bytes();
    let draw = u32::from_be_bytes([a, b, c, d]);
    let threshold = ((size - MIN_BYTES) as u64 * (1 << 32)) / (MAX_BYTES - MIN_BYTES) as u64;
    u64::from(draw) < threshold
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_at_the_format_bounds_and_uses_a_big_endian_draw() {
        let low: OpId = "0000008000000000000000000000000000000000000000000000"
            .parse()
            .unwrap();
        let high: OpId = "g000000000000000000000000000000000000000000000000000"
            .parse()
            .unwrap();
        assert!(!ends_after(low, 8_191));
        assert!(!ends_after(low, 8_192));
        assert!(ends_after(low, 8_193));
        assert!(!ends_after(high, 36_864)); // draw equals the halfway threshold
        assert!(ends_after(high, 36_865));
        let max: OpId = "zzzzzzr000000000000000000000000000000000000000000000"
            .parse()
            .unwrap();
        assert!(!ends_after(max, 65_535));
        assert!(ends_after(max, 65_536));
        assert!(ends_after(max, usize::MAX));
    }
}
