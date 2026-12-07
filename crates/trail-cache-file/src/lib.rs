//! The local envelope and atomic publication shared by read caches.

use std::{fmt::Display, path::Path, str::FromStr};

use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{self, DeserializeOwned},
};
use trail_object_id::ObjectId;

// Rotate this ID when encoding, schema, validation, or projection changes how
// previously written read caches can be used.
const COMPATIBILITY_ID: &[u8] = b"dfbc76de-3a4e-4c75-a31f-a73ee04c0099\n";

#[derive(Debug, thiserror::Error)]
pub enum Warning {
    #[error("Couldn't encode the local read cache")]
    Encode(#[from] serde_json::Error),
    #[error(transparent)]
    Write(#[from] trail_atomic_write::Error),
}

pub fn read<T: DeserializeOwned>(path: &Path, magic: &[u8], key: ObjectId) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    let (hash, payload) = bytes
        .strip_prefix(magic)?
        .strip_prefix(COMPATIBILITY_ID)?
        .split_at_checked(blake3::OUT_LEN)?;
    let json = payload.strip_prefix(&key.into_bytes())?;
    if blake3::hash(payload).as_bytes() != hash {
        return None;
    }
    serde_json::from_slice(json).ok()
}

pub fn write<T: Serialize>(
    path: &Path,
    magic: &[u8],
    key: ObjectId,
    data: &T,
) -> Result<(), Warning> {
    let mut payload = Vec::from(key.into_bytes());
    serde_json::to_writer(&mut payload, data)?;
    let mut bytes =
        Vec::with_capacity(magic.len() + COMPATIBILITY_ID.len() + blake3::OUT_LEN + payload.len());
    bytes.extend_from_slice(magic);
    bytes.extend_from_slice(COMPATIBILITY_ID);
    bytes.extend_from_slice(blake3::hash(&payload).as_bytes());
    bytes.extend_from_slice(&payload);
    trail_atomic_write::write(path, &bytes)?;
    Ok(())
}

/// Uses a value's text form as a local JSON string, including object keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Text<T>(pub T);

impl<T: Display> Serialize for Text<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

impl<'de, T: FromStr> Deserialize<'de> for Text<T>
where
    T::Err: Display,
{
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map(Self)
            .map_err(de::Error::custom)
    }
}
