//! Operation ids and entity ids.

use std::fmt;
use std::str::FromStr;

pub use trail_base32::has_only_symbols as has_only_id_symbols;

const TAG: &[u8] = b"trail-op/1\n";

/// The id of an operation: BLAKE3-256 of the tag and the canonical bytes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OpId([u8; 32]);

impl OpId {
    pub fn of(canonical_bytes: &[u8]) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(TAG);
        hasher.update(canonical_bytes);
        OpId(*hasher.finalize().as_bytes())
    }

    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Display for OpId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&trail_base32::encode(&self.0))
    }
}

impl fmt::Debug for OpId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "OpId({self})")
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error(transparent)]
pub struct ParseIdError(#[from] trail_base32::DecodeError);

impl FromStr for OpId {
    type Err = ParseIdError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Ok(OpId(trail_base32::decode(text)?))
    }
}

/// The id of an entity: the id of its `create` operation.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntityId(OpId);

impl EntityId {
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(OpId(bytes))
    }

    pub const fn as_bytes(&self) -> &[u8; 32] {
        self.0.as_bytes()
    }
}

impl From<OpId> for EntityId {
    fn from(create: OpId) -> Self {
        EntityId(create)
    }
}

impl fmt::Display for EntityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Debug for EntityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "EntityId({self})")
    }
}

impl FromStr for EntityId {
    type Err = ParseIdError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse().map(EntityId)
    }
}
