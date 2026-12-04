//! The bytes of a manifest: a header line with the format number, then one JSON
//! object.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::marker::PhantomData;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use trail_id::EntityId;
use trail_layout::Tips;
use trail_object_id::ObjectId;

use crate::{FileEntry, Hash, Manifest, TaskPath, WriteIntent};

const MAGIC: &str = "trail-file-manifest";
const FORMAT: u64 = 1;

/// What the bytes of a manifest file are.
pub(crate) enum Decoded {
    Manifest(Manifest),
    Unreadable,
    Newer(u64),
}

/// A value that is stored as its text form.
struct Text<T>(T);

impl<T: Display> Serialize for Text<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

impl<'de, T: FromStr<Err: Display>> Deserialize<'de> for Text<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor<T>(PhantomData<T>);

        impl<T: FromStr<Err: Display>> de::Visitor<'_> for Visitor<T> {
            type Value = Text<T>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a string")
            }

            fn visit_str<E: de::Error>(self, text: &str) -> Result<Text<T>, E> {
                text.parse().map(Text).map_err(E::custom)
            }
        }

        deserializer.deserialize_str(Visitor(PhantomData))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredManifest {
    tips: StoredTips,
    #[serde(skip_serializing_if = "Option::is_none")]
    intent: Option<StoredIntent>,
    files: Vec<StoredFile>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredTips {
    #[serde(skip_serializing_if = "Option::is_none")]
    identities: Option<Text<ObjectId>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tasks: Option<Text<ObjectId>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    projects: Option<Text<ObjectId>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredIntent {
    tips: StoredTips,
    files: Vec<StoredIntentFile>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredIntentFile {
    path: Text<TaskPath>,
    hash: Text<Hash>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredFile {
    path: Text<TaskPath>,
    entity: Text<EntityId>,
    hash: Text<Hash>,
    size: u64,
    mtime_ns: u128,
    racy: bool,
}

pub(crate) fn encode(manifest: &Manifest) -> Result<Vec<u8>, serde_json::Error> {
    let stored = StoredManifest {
        tips: stored_tips(&manifest.tips),
        intent: manifest.intent.as_ref().map(|intent| StoredIntent {
            tips: stored_tips(&intent.tips),
            files: intent
                .files
                .iter()
                .map(|(path, &hash)| StoredIntentFile {
                    path: Text(path.clone()),
                    hash: Text(hash),
                })
                .collect(),
        }),
        files: manifest
            .files
            .iter()
            .map(|(path, entry)| StoredFile {
                path: Text(path.clone()),
                entity: Text(entry.entity),
                hash: Text(entry.hash),
                size: entry.size,
                mtime_ns: entry.mtime_ns,
                racy: entry.racy,
            })
            .collect(),
    };
    let mut bytes = format!("{MAGIC} {FORMAT}\n").into_bytes();
    serde_json::to_writer(&mut bytes, &stored)?;
    bytes.push(b'\n');
    Ok(bytes)
}

pub(crate) fn decode(bytes: &[u8]) -> Decoded {
    let Some((version, body)) = split_header(bytes) else {
        return Decoded::Unreadable;
    };
    if version > FORMAT {
        return Decoded::Newer(version);
    }
    if version != FORMAT {
        return Decoded::Unreadable;
    }
    serde_json::from_slice(body)
        .ok()
        .and_then(read)
        .map_or(Decoded::Unreadable, Decoded::Manifest)
}

fn split_header(bytes: &[u8]) -> Option<(u64, &[u8])> {
    let rest = bytes.strip_prefix(MAGIC.as_bytes())?.strip_prefix(b" ")?;
    let end = rest.iter().position(|&byte| byte == b'\n')?;
    let (version, body) = rest.split_at_checked(end + 1)?;
    let version = std::str::from_utf8(version).ok()?.trim_end().parse().ok()?;
    Some((version, body))
}

/// `None` if a path occurs twice.
fn read(stored: StoredManifest) -> Option<Manifest> {
    let intent = match stored.intent {
        Some(intent) => Some(WriteIntent {
            tips: tips(intent.tips),
            files: by_path(
                intent
                    .files
                    .into_iter()
                    .map(|file| (file.path.0, file.hash.0)),
            )?,
        }),
        None => None,
    };
    let files = by_path(stored.files.into_iter().map(|file| {
        let entry = FileEntry {
            entity: file.entity.0,
            hash: file.hash.0,
            size: file.size,
            mtime_ns: file.mtime_ns,
            racy: file.racy,
        };
        (file.path.0, entry)
    }))?;
    Some(Manifest {
        tips: tips(stored.tips),
        intent,
        files,
    })
}

fn by_path<T>(items: impl Iterator<Item = (TaskPath, T)>) -> Option<BTreeMap<TaskPath, T>> {
    let mut files = BTreeMap::new();
    for (path, item) in items {
        if files.insert(path, item).is_some() {
            return None;
        }
    }
    Some(files)
}

fn stored_tips(tips: &Tips) -> StoredTips {
    StoredTips {
        identities: tips.identities.map(Text),
        tasks: tips.tasks.map(Text),
        projects: tips.projects.map(Text),
    }
}

fn tips(stored: StoredTips) -> Tips {
    Tips {
        identities: stored.identities.map(|tip| tip.0),
        tasks: stored.tasks.map(|tip| tip.0),
        projects: stored.projects.map(|tip| tip.0),
    }
}
