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
    pub tasks: BTreeMap<Text<EntityId>, TaskRow>,
    pub projects: BTreeMap<Text<EntityId>, String>,
    pub identities: BTreeMap<Text<EntityId>, IdentityRow>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskRow {
    pub project: Text<EntityId>,
    pub status: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "trail_jcs::present"
    )]
    pub resolution: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "trail_jcs::present"
    )]
    pub parent: Option<Text<EntityId>>,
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
