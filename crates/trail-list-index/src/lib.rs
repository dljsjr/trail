//! The tree-keyed facts a task lookup needs. Schema words remain data here.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use trail_cache_file::{Text, Warning};
use trail_id::EntityId;
use trail_object_id::ObjectId;

const MAGIC: &[u8] = b"trail-list-index 1\n";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Index {
    #[serde(with = "id_map")]
    pub tasks: BTreeMap<EntityId, TaskRow>,
    #[serde(with = "id_map")]
    pub projects: BTreeMap<EntityId, String>,
    #[serde(with = "id_map")]
    pub identities: BTreeMap<EntityId, IdentityRow>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskRow {
    #[serde(with = "id")]
    pub project: EntityId,
    pub status: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "trail_jcs::present"
    )]
    pub resolution: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "optional_id")]
    pub parent: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legacy_keys: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty", with = "ids")]
    pub blockers: BTreeSet<EntityId>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty", with = "ids")]
    pub dependencies: BTreeSet<EntityId>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IdentityRow {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
}

impl Index {
    pub fn read(cache_dir: &Path, tree: ObjectId) -> Option<Self> {
        trail_cache_file::read(&cache_dir.join("index"), MAGIC, tree)
    }

    pub fn write(&self, cache_dir: &Path, tree: ObjectId) -> Result<(), Warning> {
        trail_cache_file::write(&cache_dir.join("index"), MAGIC, tree, self)
    }
}

mod id_map {
    use super::*;

    pub(super) fn serialize<S: Serializer, V: Serialize>(
        map: &BTreeMap<EntityId, V>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_map(map.iter().map(|(id, value)| (Text(id), value)))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>, V: Deserialize<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<EntityId, V>, D::Error> {
        BTreeMap::<Text<EntityId>, V>::deserialize(deserializer).map(|map| {
            map.into_iter()
                .map(|(Text(id), value)| (id, value))
                .collect()
        })
    }
}

mod id {
    use super::*;

    pub(super) fn serialize<S: Serializer>(
        id: &EntityId,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        Text(id).serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<EntityId, D::Error> {
        Text::deserialize(deserializer).map(|Text(id)| id)
    }
}

mod optional_id {
    use super::*;

    pub(super) fn serialize<S: Serializer>(
        id: &Option<EntityId>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        id.map(Text).serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<EntityId>, D::Error> {
        id::deserialize(deserializer).map(Some)
    }
}

mod ids {
    use super::*;

    pub(super) fn serialize<S: Serializer>(
        ids: &BTreeSet<EntityId>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(ids.iter().map(Text))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeSet<EntityId>, D::Error> {
        BTreeSet::<Text<EntityId>>::deserialize(deserializer)
            .map(|ids| ids.into_iter().map(|id| id.0).collect())
    }
}
