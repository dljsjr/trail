//! The local envelope and atomic publication shared by read caches.

use std::{
    error::Error as StdError,
    fmt::{self, Display},
    marker::PhantomData,
    path::{Path, PathBuf},
    str::FromStr,
};

use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{self, DeserializeOwned},
};
use trail_object_id::ObjectId;

// Rotate this ID when encoding, schema, validation, or projection changes how
// previously written read caches can be used.
const COMPATIBILITY_ID: &[u8] = b"68e11552-5331-4aaf-9879-0bc4baf8571d\n";

#[derive(Debug, thiserror::Error)]
#[error("Couldn't save Trail's local read cache: {path}")]
pub struct Warning {
    path: PathBuf,
    #[source]
    source: Box<dyn StdError + Send + Sync>,
}

pub fn read<T: DeserializeOwned>(path: &Path, magic: &[u8], key: ObjectId) -> Option<T> {
    read_entry(path, magic, Some(key)).map(|(_, value)| value)
}

pub fn read_keyed<T: DeserializeOwned>(path: &Path, magic: &[u8]) -> Option<(ObjectId, T)> {
    read_entry(path, magic, None)
}

fn read_entry<T: DeserializeOwned>(
    path: &Path,
    magic: &[u8],
    expected: Option<ObjectId>,
) -> Option<(ObjectId, T)> {
    let bytes = std::fs::read(path).ok()?;
    let (hash, payload) = bytes
        .strip_prefix(magic)?
        .strip_prefix(COMPATIBILITY_ID)?
        .split_at_checked(blake3::OUT_LEN)?;
    let (key, json) = payload.split_first_chunk::<20>()?;
    let key = (*key).into();
    if expected.is_some_and(|expected| expected != key) || blake3::hash(payload).as_bytes() != hash
    {
        return None;
    }
    Some((key, serde_json::from_slice(json).ok()?))
}

pub fn write<T: Serialize>(
    directory: &Path,
    name: &str,
    magic: &[u8],
    key: ObjectId,
    data: &T,
) -> Result<(), Warning> {
    let warning = |source| Warning {
        path: directory.join(name),
        source,
    };
    let key = key.into_bytes();
    let mut bytes =
        Vec::with_capacity(magic.len() + COMPATIBILITY_ID.len() + blake3::OUT_LEN + key.len());
    bytes.extend_from_slice(magic);
    bytes.extend_from_slice(COMPATIBILITY_ID);
    let hash_at = bytes.len();
    bytes.extend_from_slice(&[0; blake3::OUT_LEN]);
    let payload_at = bytes.len();
    bytes.extend_from_slice(&key);
    serde_json::to_writer(&mut bytes, data).map_err(|source| warning(Box::new(source)))?;
    let (header, payload) = bytes.split_at_mut(payload_at);
    header[hash_at..].copy_from_slice(blake3::hash(payload).as_bytes());
    trail_atomic_write::write(directory, name, &bytes)
        .map_err(|source| warning(Box::new(source)))?;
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
        deserializer.deserialize_str(TextVisitor(PhantomData))
    }
}

struct TextVisitor<T>(PhantomData<T>);

impl<T: FromStr> de::Visitor<'_> for TextVisitor<T>
where
    T::Err: Display,
{
    type Value = Text<T>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a string")
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<Self::Value, E> {
        text.parse().map(Text).map_err(E::custom)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const MAGIC: &[u8] = b"trail-test-cache 1\n";
    const DATA: &str = "cache value";

    fn key() -> ObjectId {
        [1; 20].into()
    }

    fn corrupt(mutate: impl FnOnce(&mut Vec<u8>)) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cache");
        write(dir.path(), "cache", MAGIC, key(), &DATA).unwrap();
        assert_eq!(read::<String>(&file, MAGIC, key()).as_deref(), Some(DATA));
        let mut bytes = std::fs::read(&file).unwrap();
        mutate(&mut bytes);
        std::fs::write(&file, bytes).unwrap();
        assert_eq!(read::<String>(&file, MAGIC, key()), None);
    }

    #[test]
    fn a_written_cache_signs_the_key_and_json_as_one_payload() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cache");

        write(dir.path(), "cache", MAGIC, key(), &DATA).unwrap();

        let bytes = std::fs::read(&file).unwrap();
        let (hash, payload) = bytes
            .strip_prefix(MAGIC)
            .unwrap()
            .strip_prefix(COMPATIBILITY_ID)
            .unwrap()
            .split_at(blake3::OUT_LEN);
        assert_eq!(
            payload,
            [key().into_bytes().as_slice(), br#""cache value""#].concat()
        );
        assert_eq!(hash, blake3::hash(payload).as_bytes());
    }

    #[test]
    fn cached_text_decodes_plain_and_escaped_strings() {
        use std::collections::BTreeMap;

        let values: BTreeMap<Text<u16>, Text<u16>> =
            serde_json::from_str(r#"{"17":"\u0032\u0033"}"#).unwrap();

        assert_eq!(values, BTreeMap::from([(Text(17), Text(23))]));
        assert!(serde_json::from_str::<Text<u16>>(r#""not an integer""#).is_err());
    }

    #[test]
    fn a_parseable_change_to_the_payload_is_a_miss() {
        corrupt(|bytes| {
            let json = bytes.strip_suffix(br#""cache value""#).unwrap().len();
            let first_letter = bytes.get_mut(json + 1).unwrap();
            *first_letter = b'C';
        });
    }

    #[test]
    fn a_torn_file_is_a_miss() {
        corrupt(|bytes| {
            bytes.pop();
        });
    }

    #[test]
    fn another_compatibility_id_is_a_miss() {
        corrupt(|bytes| {
            *bytes.get_mut(MAGIC.len()).unwrap() = b'0';
        });
    }

    #[test]
    fn a_newer_local_format_is_a_miss() {
        corrupt(|bytes| {
            let version = bytes.strip_prefix(b"trail-test-cache ").unwrap().len();
            let version = bytes.len() - version;
            *bytes.get_mut(version).unwrap() = b'2';
        });
    }

    #[test]
    fn another_content_key_is_a_miss_even_with_valid_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cache");
        write(dir.path(), "cache", MAGIC, key(), &DATA).unwrap();
        assert_eq!(read::<String>(&file, MAGIC, [2; 20].into()), None);
    }
}
