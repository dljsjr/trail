//! An entity projection persisted separately from its authoritative log.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de, ser};
use serde_json::value::RawValue;
use trail_cache_file::{Text, Warning};
use trail_id::{EntityId, OpId};
use trail_jcs::{Value, canonical_text};
use trail_log::{ConflictValues, ObservedConflict, Values};
use trail_object_id::ObjectId;
use trail_op::{EntityType, Timestamp};
use trail_payload::{FieldName, Placement, Relation, RelationType};
use trail_projection::Projection;

const MAGIC: &[u8] = b"trail-state-record 1\n";

pub fn read(
    cache_dir: &Path,
    entity: EntityId,
    ty: EntityType,
    log: ObjectId,
) -> Option<Projection> {
    let record: Image = trail_cache_file::read(&path(cache_dir, entity), MAGIC, log)?;
    if record.entity.0 != entity || record.entity_type != ty.as_str() {
        return None;
    }
    record.into_projection(ty)
}

pub fn write(cache_dir: &Path, log: ObjectId, projection: Projection) -> Result<(), Warning> {
    let path = path(cache_dir, projection.entity);
    trail_cache_file::write(&path, MAGIC, log, &Image::from(projection))
}

fn path(cache_dir: &Path, entity: EntityId) -> PathBuf {
    cache_dir.join("records").join(entity.to_string())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Image {
    entity: Text<EntityId>,
    entity_type: String,
    fields: BTreeMap<Text<FieldName>, Json>,
    body: String,
    relations: BTreeSet<(Text<RelationType>, Text<EntityId>)>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "trail_jcs::present"
    )]
    placement: Option<Place>,
    conflicts: Vec<Conflict>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "trail_jcs::present"
    )]
    created_at: Option<u64>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "trail_jcs::present"
    )]
    updated_at: Option<u64>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Place {
    project: Text<EntityId>,
    kind: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "trail_jcs::present"
    )]
    parent: Option<Text<EntityId>>,
}

struct Json(Value);

impl Serialize for Json {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let text = canonical_text(&self.0).map_err(ser::Error::custom)?;
        RawValue::from_string(text)
            .map_err(ser::Error::custom)?
            .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Value::deserialize(deserializer)? {
            Value::Null => Err(de::Error::custom("A field without a value must be absent")),
            value => Ok(Self(value)),
        }
    }
}

impl From<Projection> for Image {
    fn from(projection: Projection) -> Self {
        Self {
            entity: Text(projection.entity),
            entity_type: projection.entity_type.as_str().into(),
            fields: projection
                .fields
                .into_iter()
                .map(|(name, value)| (Text(name), Json(value)))
                .collect(),
            body: projection.body,
            relations: projection
                .relations
                .into_iter()
                .map(|relation| (Text(relation.relation), Text(relation.peer)))
                .collect(),
            placement: projection.placement.map(|place| Place {
                project: Text(place.project),
                kind: place.kind,
                parent: place.parent.map(Text),
            }),
            conflicts: projection
                .open_conflicts
                .into_iter()
                .map(Conflict::from)
                .collect(),
            created_at: projection.created_at.map(Timestamp::millis),
            updated_at: projection.updated_at.map(Timestamp::millis),
        }
    }
}

impl Image {
    fn into_projection(self, ty: EntityType) -> Option<Projection> {
        Some(Projection {
            entity: self.entity.0,
            entity_type: ty,
            fields: self
                .fields
                .into_iter()
                .map(|(Text(name), Json(value))| (name, value))
                .collect(),
            body: self.body,
            relations: self
                .relations
                .into_iter()
                .map(|(Text(relation), Text(peer))| Relation { relation, peer })
                .collect(),
            placement: self.placement.map(|place| Placement {
                project: place.project.0,
                kind: place.kind,
                parent: place.parent.map(|id| id.0),
            }),
            open_conflicts: self
                .conflicts
                .into_iter()
                .map(Conflict::into_observed)
                .collect(),
            created_at: self.created_at.map(Timestamp::try_from).transpose().ok()?,
            updated_at: self.updated_at.map(Timestamp::try_from).transpose().ok()?,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Conflict {
    id: Text<OpId>,
    parents: Vec<Text<OpId>>,
    base_rank: (u64, Text<OpId>),
    values: Part,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Part {
    Field {
        name: Text<FieldName>,
        base: FieldValue,
        sides: Vec<Side<FieldValue>>,
    },
    Body {
        base: String,
        sides: Vec<Side<String>>,
    },
}

/// Keep the log's ordering keys instead of deriving them again on a cache hit.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Side<T> {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "trail_jcs::present"
    )]
    key: Option<OrderKey>,
    value: T,
}

struct OrderKey(Vec<u8>);

impl Serialize for OrderKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let text = std::str::from_utf8(&self.0).map_err(ser::Error::custom)?;
        serializer.serialize_str(text)
    }
}

impl<'de> Deserialize<'de> for OrderKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(|text| Self(text.into_bytes()))
    }
}

impl<T> Side<T> {
    fn new((key, value): (Option<Vec<u8>>, T)) -> Self {
        Self {
            key: key.map(OrderKey),
            value,
        }
    }

    fn into_pair(self) -> (Option<Vec<u8>>, T) {
        (self.key.map(|key| key.0), self.value)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FieldValue {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "trail_jcs::present"
    )]
    value: Option<Json>,
}

impl From<Option<Value>> for FieldValue {
    fn from(value: Option<Value>) -> Self {
        Self {
            value: value.map(Json),
        }
    }
}

impl From<ObservedConflict> for Conflict {
    fn from(conflict: ObservedConflict) -> Self {
        let values = match conflict.values {
            ConflictValues::Field { name, values } => Part::Field {
                name: Text(name),
                base: values.base.into(),
                sides: values
                    .sides
                    .into_iter()
                    .map(|(key, value)| Side::new((key, value.into())))
                    .collect(),
            },
            ConflictValues::Body(values) => Part::Body {
                base: values.base,
                sides: values.sides.into_iter().map(Side::new).collect(),
            },
        };
        Self {
            id: Text(conflict.id),
            parents: conflict.parents.into_iter().map(Text).collect(),
            base_rank: (conflict.base_rank.0, Text(conflict.base_rank.1)),
            values,
        }
    }
}

impl Conflict {
    fn into_observed(self) -> ObservedConflict {
        let values = match self.values {
            Part::Field {
                name: Text(name),
                base,
                sides,
            } => ConflictValues::Field {
                name,
                values: Values {
                    base: base.value.map(|value| value.0),
                    sides: sides
                        .into_iter()
                        .map(Side::into_pair)
                        .map(|(key, field)| (key, field.value.map(|value| value.0)))
                        .collect(),
                },
            },
            Part::Body { base, sides } => ConflictValues::Body(Values {
                base,
                sides: sides.into_iter().map(Side::into_pair).collect(),
            }),
        };
        ObservedConflict {
            id: self.id.0,
            parents: self.parents.into_iter().map(|id| id.0).collect(),
            base_rank: (self.base_rank.0, self.base_rank.1.0),
            values,
        }
    }
}
