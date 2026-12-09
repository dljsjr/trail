//! The tree-keyed facts a task lookup needs. Schema words remain data here.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    marker::PhantomData,
    path::Path,
};

use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{MapAccess, SeqAccess, Visitor},
};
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
    pub fn read(cache_dir: &Path) -> Option<(ObjectId, Self)> {
        trail_cache_file::read_keyed(&cache_dir.join("index"), MAGIC)
    }

    pub fn write(&self, cache_dir: &Path, tree: ObjectId) -> Result<(), Warning> {
        trail_cache_file::write(cache_dir, "index", MAGIC, tree, self)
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
        deserializer.deserialize_map(IdMap(PhantomData))
    }

    struct IdMap<V>(PhantomData<V>);

    impl<'de, V: Deserialize<'de>> Visitor<'de> for IdMap<V> {
        type Value = BTreeMap<EntityId, V>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a map")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<Self::Value, A::Error> {
            let mut map = BTreeMap::new();
            while let Some((Text(id), value)) = entries.next_entry()? {
                map.insert(id, value);
            }
            Ok(map)
        }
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
        deserializer.deserialize_seq(IdSet)
    }

    struct IdSet;

    impl<'de> Visitor<'de> for IdSet {
        type Value = BTreeSet<EntityId>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a sequence")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut entries: A) -> Result<Self::Value, A::Error> {
            let mut set = BTreeSet::new();
            while let Some(Text(id)) = entries.next_element()? {
                set.insert(id);
            }
            Ok(set)
        }
    }
}
