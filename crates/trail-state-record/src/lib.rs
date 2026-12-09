//! The local task-show record, keyed to the history that supplied it.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use trail_cache_file::{Text, Warning};
use trail_entity::{CheckedField, Placement, Task, TaskConflict};
use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_log::{CanonicalSides, ConflictValues, OpenConflict, Values};
use trail_object_id::ObjectId;
use trail_op::{EntityType, Timestamp};
use trail_payload::{FieldName, RelationType};
use trail_schema::{Schema, fields};

const MAGIC: &[u8] = b"trail-state-record 1\n";
const RECORDS: &str = "records";

pub fn read(cache_dir: &Path, id: EntityId, log: ObjectId, schema: &Schema) -> Option<Task> {
    let image: Image = trail_cache_file::read(&path(cache_dir, id), MAGIC, log)?;
    if image.entity.0 != id {
        return None;
    }
    image.into_task(schema)
}

pub fn write(cache_dir: &Path, log: ObjectId, task: &Task) -> Result<(), Warning> {
    trail_cache_file::write(
        &cache_dir.join(RECORDS),
        &task.id.to_string(),
        MAGIC,
        log,
        &Image::from(task),
    )
}

fn path(cache_dir: &Path, entity: EntityId) -> PathBuf {
    cache_dir.join(RECORDS).join(entity.to_string())
}

type Relations = BTreeMap<RelationType, BTreeSet<EntityId>>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Image {
    entity: Text<EntityId>,
    placement: Place,
    title: String,
    status: String,
    priority: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "trail_jcs::present"
    )]
    resolution: Option<String>,
    assignee: Text<EntityId>,
    reporter: Text<EntityId>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "trail_jcs::present"
    )]
    legacy_keys: Option<Vec<String>>,
    body: String,
    #[serde(with = "relations")]
    relations: Relations,
    conflicts: Vec<Conflict>,
    created_at: u64,
    updated_at: u64,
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

impl From<&Task> for Image {
    fn from(task: &Task) -> Self {
        Self {
            entity: Text(task.id),
            placement: Place {
                project: Text(task.placement.project),
                kind: task.placement.kind.as_str().to_owned(),
                parent: task.placement.parent.map(Text),
            },
            title: task.title.as_str().to_owned(),
            status: task.status.as_str().to_owned(),
            priority: task.priority.as_str().to_owned(),
            resolution: task
                .resolution
                .as_ref()
                .map(|value| value.as_str().to_owned()),
            assignee: Text(task.assignee),
            reporter: Text(task.reporter),
            legacy_keys: task.legacy_keys.clone(),
            body: task.body.clone(),
            relations: task.relations.clone(),
            conflicts: task.conflicts.iter().cloned().map(Conflict::from).collect(),
            created_at: task.created_at.millis(),
            updated_at: task.updated_at.millis(),
        }
    }
}

impl Image {
    fn into_task(self, schema: &Schema) -> Option<Task> {
        if !fields::can_report_task(self.reporter.0)
            || self
                .relations
                .keys()
                .any(|relation| !schema.relation_types().contains(relation))
        {
            return None;
        }
        let resolution = match self.resolution.as_deref() {
            Some(word) => Some(schema.stored_task_resolution(word)?.clone()),
            None => None,
        };
        let legacy_keys = match self.legacy_keys {
            Some(keys) => Some(fields::stored_string_order(keys)?),
            None => None,
        };
        Some(Task {
            id: self.entity.0,
            placement: Placement {
                project: self.placement.project.0,
                kind: schema.stored_task_kind(&self.placement.kind)?.clone(),
                parent: self.placement.parent.map(|id| id.0),
            },
            title: self.title.parse().ok()?,
            status: schema.stored_task_status(&self.status)?.clone(),
            priority: schema.stored_task_priority(&self.priority)?.clone(),
            resolution,
            assignee: self.assignee.0,
            reporter: self.reporter.0,
            legacy_keys,
            body: self.body,
            relations: self.relations,
            conflicts: self
                .conflicts
                .into_iter()
                .map(Conflict::into_open)
                .collect::<Option<_>>()?,
            created_at: Timestamp::try_from(self.created_at).ok()?,
            updated_at: Timestamp::try_from(self.updated_at).ok()?,
        })
    }
}

mod relations {
    use super::*;

    pub(super) fn serialize<S: Serializer>(
        relations: &Relations,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(relations.iter().flat_map(|(relation, peers)| {
            peers.iter().map(move |peer| (Text(relation), Text(peer)))
        }))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Relations, D::Error> {
        struct Rows;
        impl<'de> de::Visitor<'de> for Rows {
            type Value = Relations;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a list of relation and peer pairs")
            }

            fn visit_seq<A: de::SeqAccess<'de>>(self, mut rows: A) -> Result<Relations, A::Error> {
                let mut relations = Relations::new();
                while let Some((Text(relation), Text(peer))) = rows.next_element()? {
                    relations.entry(relation).or_default().insert(peer);
                }
                Ok(relations)
            }
        }
        deserializer.deserialize_seq(Rows)
    }
}

#[derive(Serialize)]
struct Json(Value);

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Value::deserialize(deserializer)? {
            Value::Null => Err(de::Error::custom("A field without a value must be absent")),
            value => Ok(Self(value)),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Conflict {
    id: Text<OpId>,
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
    key: Option<String>,
    value: T,
}

impl<T> Side<T> {
    fn new((key, value): (Option<String>, T)) -> Self {
        Self { key, value }
    }

    fn into_pair(self) -> (Option<String>, T) {
        (self.key, self.value)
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

impl From<Option<CheckedField>> for FieldValue {
    fn from(value: Option<CheckedField>) -> Self {
        Self {
            value: value.map(|field| {
                Json(match field {
                    CheckedField::Value(value) => value,
                    CheckedField::Identity(id) => Value::String(id.to_string()),
                })
            }),
        }
    }
}

impl FieldValue {
    fn into_checked(self, field: &FieldName) -> Option<Option<CheckedField>> {
        if fields::is_identity_reference(EntityType::Task, field) {
            let id = self.value?.0.as_str()?.parse().ok()?;
            if field == &fields::REPORTER && !fields::can_report_task(id) {
                return None;
            }
            Some(Some(CheckedField::Identity(id)))
        } else {
            Some(self.value.map(|json| CheckedField::Value(json.0)))
        }
    }
}

impl From<TaskConflict> for Conflict {
    fn from(conflict: TaskConflict) -> Self {
        let values = match conflict.values {
            ConflictValues::Field { name, values } => Part::Field {
                name: Text(name),
                base: values.base.into(),
                sides: values
                    .sides
                    .into_entries()
                    .map(|(key, value)| Side::new((key, value.into())))
                    .collect(),
            },
            ConflictValues::Body(values) => Part::Body {
                base: values.base,
                sides: values.sides.into_entries().map(Side::new).collect(),
            },
        };
        Self {
            id: Text(conflict.id),
            base_rank: (conflict.base_rank.0, Text(conflict.base_rank.1)),
            values,
        }
    }
}

impl Conflict {
    fn into_open(self) -> Option<TaskConflict> {
        let values = match self.values {
            Part::Field {
                name: Text(name),
                base,
                sides,
            } => {
                let base = base.into_checked(&name)?;
                let sides = sides
                    .into_iter()
                    .map(|side| {
                        let (key, value) = side.into_pair();
                        Some((key, value.into_checked(&name)?))
                    })
                    .collect::<Option<_>>()?;
                ConflictValues::Field {
                    name,
                    values: Values {
                        base,
                        sides: CanonicalSides::from_map(sides)?,
                    },
                }
            }
            Part::Body { base, sides } => ConflictValues::Body(Values {
                base,
                sides: CanonicalSides::from_map(sides.into_iter().map(Side::into_pair).collect())?,
            }),
        };
        Some(OpenConflict {
            id: self.id.0,
            base_rank: (self.base_rank.0, self.base_rank.1.0),
            values,
        })
    }
}
