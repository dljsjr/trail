use std::{fmt, marker::PhantomData, str::FromStr};

use serde::{
    Deserialize, Deserializer,
    de::{DeserializeOwned, MapAccess, Visitor, value::MapAccessDeserializer},
};
use trail_id::{EntityId, OpId};
use trail_jcs::{Object, Value};
use trail_op::{CanonicalObject, EntityType, OpKind, Operation, Revision};

use crate::{
    Conflict, ConflictPart, Create, Error, Part, Payload, Placement, Relation, Resolve, Target,
    TaskLocation, payload::ConflictKind,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateWire {
    fields: Object,
    #[serde(default, deserialize_with = "trail_jcs::present")]
    body: Option<String>,
    #[serde(default, deserialize_with = "trail_jcs::present")]
    placement: Option<OnlyObject<PlacementWire>>,
    #[serde(default, deserialize_with = "trail_jcs::present")]
    parent: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlacementWire {
    kind: String,
    #[serde(default, deserialize_with = "trail_jcs::present")]
    parent: Option<String>,
    project: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FieldWire {
    field: String,
    value: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnsetFieldWire {
    field: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BodyWire {
    body: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveWire {
    parent: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RelationWire {
    relation: String,
    peer: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TargetWire {
    entity: String,
    part: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConcurrentMetadata {
    base: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConflictWire {
    kind: ConflictKind,
    parents: Vec<String>,
    targets: Vec<OnlyObject<TargetWire>>,
    metadata: OnlyObject<ConcurrentMetadata>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResolveWire {
    parents: Vec<String>,
    targets: Vec<OnlyObject<TargetWire>>,
}

struct OnlyObject<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for OnlyObject<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // A derived struct alone also accepts a sequence of its fields.
        deserializer.deserialize_map(ObjectVisitor(PhantomData))
    }
}

struct ObjectVisitor<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
    type Value = OnlyObject<T>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON object")
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        T::deserialize(MapAccessDeserializer::new(map)).map(OnlyObject)
    }
}

pub fn decode(operation: &Operation) -> Result<Payload, Error> {
    let object = operation.payload();
    Ok(match operation.kind() {
        OpKind::Create => Payload::Create(decode_create(operation)?),
        OpKind::SetField => {
            let FieldWire { field, value } = wire(object)?;
            if value == Value::Null {
                return Err(Error::WrongForm {
                    member: "value",
                    expected: "a value other than null",
                });
            }
            Payload::SetField {
                field: named(&field, "field", "a field name")?,
                value,
            }
        }
        OpKind::UnsetField => {
            let UnsetFieldWire { field } = wire(object)?;
            Payload::UnsetField {
                field: named(&field, "field", "a field name")?,
            }
        }
        OpKind::SetBody => Payload::SetBody(wire::<BodyWire>(object)?.body),
        OpKind::AddRelation => Payload::AddRelation(relation(wire(object)?)?),
        OpKind::RemoveRelation => Payload::RemoveRelation(relation(wire(object)?)?),
        OpKind::Move => {
            let MoveWire { parent } = wire(object)?;
            Payload::Move(named(&parent, "parent", "an ID")?)
        }
        OpKind::Conflict => {
            Payload::Conflict(conflict(wire(object)?, operation.subject().entity())?)
        }
        OpKind::Resolve => Payload::Resolve(resolve(wire(object)?, operation.subject().entity())?),
    })
}

fn wire<T: DeserializeOwned>(payload: &CanonicalObject) -> Result<T, Error> {
    payload
        .object()
        .deserialize_as()
        .map_err(|source| with_wire_location::<T>(payload, source))
}

fn with_wire_location<T: DeserializeOwned>(
    payload: &CanonicalObject,
    source: serde_json::Error,
) -> Error {
    let diagnostic = payload
        .to_bytes()
        .ok()
        .and_then(|bytes| serde_json::from_slice::<T>(&bytes).err())
        .unwrap_or(source);
    trail_jcs::Error::Decode(diagnostic).into()
}

/// Decodes the create of an entity of the given type.
pub fn decode_create(operation: &Operation) -> Result<Create, Error> {
    match operation.entity_type() {
        EntityType::Task => Ok(decode_task_create(operation)?.map_location(Some)),
        EntityType::Project | EntityType::Identity => {
            let data: CreateWire = wire(operation.payload())?;
            if data.placement.is_some() {
                return Err(Error::ForbiddenMember("placement"));
            }
            if data.parent.is_some() {
                return Err(Error::ForbiddenMember("parent"));
            }
            create(data, None)
        }
    }
}

/// Decodes the create of a task, which must name its parent.
pub fn decode_task_create(operation: &Operation) -> Result<Create<TaskLocation>, Error> {
    let mut data: CreateWire = wire(operation.payload())?;
    let location = if operation.revision() == Revision::TaskChanges {
        if data.placement.is_some() {
            return Err(Error::ForbiddenMember("placement"));
        }
        let parent = data
            .parent
            .as_deref()
            .ok_or(Error::MissingMember("parent"))?;
        TaskLocation::Parent(named(parent, "parent", "an ID")?)
    } else {
        if data.parent.is_some() {
            return Err(Error::ForbiddenMember("parent"));
        }
        if data.fields.get("kind").is_some() {
            return Err(Error::ForbiddenMember("fields.kind"));
        }
        let placement = data
            .placement
            .take()
            .ok_or(Error::MissingMember("placement"))?;
        TaskLocation::Legacy(decode_placement(placement.0)?)
    };
    create(data, location)
}

fn create<L>(wire: CreateWire, location: L) -> Result<Create<L>, Error> {
    let fields = wire
        .fields
        .into_iter()
        .map(|(name, value)| match (name.parse(), value) {
            (Ok(name), value) if value != Value::Null => Some((name, value)),
            _ => None,
        })
        .collect::<Option<_>>()
        .ok_or(Error::WrongForm {
            member: "fields",
            expected: "an object of field names and values that are not null",
        })?;
    Ok(Create {
        fields,
        body: wire.body.unwrap_or_default(),
        location,
    })
}

fn decode_placement(wire: PlacementWire) -> Result<Placement, Error> {
    Ok(Placement {
        kind: wire.kind,
        parent: wire
            .parent
            .as_deref()
            .map(|id| named(id, "parent", "an ID"))
            .transpose()?,
        project: named(&wire.project, "project", "an ID")?,
    })
}

fn relation(wire: RelationWire) -> Result<Relation, Error> {
    Ok(Relation {
        relation: named(&wire.relation, "relation", "a relation type")?,
        peer: named(&wire.peer, "peer", "an ID")?,
    })
}

fn conflict(wire: ConflictWire, own: Option<EntityId>) -> Result<Conflict, Error> {
    let ConflictWire {
        kind: ConflictKind::Concurrent,
        parents,
        targets: named_targets,
        metadata,
    } = wire;
    let parents = ids(parents, "a non-empty set of IDs")?;
    if parents.is_empty() {
        return Err(Error::WrongForm {
            member: "parents",
            expected: "a non-empty set of IDs",
        });
    }
    let [OnlyObject(target)] = match named_targets.try_into() {
        Ok(target) => target,
        Err(wires) => {
            // Keep the form error for an invalid set even when its count is wrong.
            targets(wires)?;
            return Err(Error::WrongForm {
                member: "targets",
                expected: "exactly one target",
            });
        }
    };
    let target = decode_target(target)?;
    check_own_entity(target.entity, own)?;
    let part = match target.part {
        Part::Field(name) => ConflictPart::Field(name),
        Part::Body => ConflictPart::Body,
        Part::Parent => ConflictPart::Parent,
        Part::Relation(_) => {
            return Err(Error::WrongForm {
                member: "targets",
                expected: "a field, the body, or the parent",
            });
        }
    };
    let base = named(&metadata.0.base, "base", "an ID")?;
    Ok(Conflict {
        parents,
        base,
        part,
    })
}

fn resolve(wire: ResolveWire, own: Option<EntityId>) -> Result<Resolve, Error> {
    let parents = ids(wire.parents, "a set of IDs")?;
    let targets = targets(wire.targets)?;
    for target in &targets {
        check_own_entity(target.entity, own)?;
    }
    Ok(Resolve { parents, targets })
}

fn check_own_entity(target: EntityId, own: Option<EntityId>) -> Result<(), Error> {
    if Some(target) == own {
        Ok(())
    } else {
        Err(Error::WrongForm {
            member: "targets",
            expected: "parts of the item that the change belongs to",
        })
    }
}

fn targets(wires: Vec<OnlyObject<TargetWire>>) -> Result<Vec<Target>, Error> {
    // Canonical target objects sort first by the ID, then by the ASCII part name.
    if wires.is_empty()
        || !wires
            .windows(2)
            .all(|pair| (&pair[0].0.entity, &pair[0].0.part) < (&pair[1].0.entity, &pair[1].0.part))
    {
        return Err(wrong_target_set());
    }
    wires
        .into_iter()
        .map(|OnlyObject(wire)| decode_target(wire))
        .collect()
}

fn decode_target(wire: TargetWire) -> Result<Target, Error> {
    Ok(Target {
        entity: wire.entity.parse().map_err(|_| wrong_target_set())?,
        part: wire.part.parse().map_err(|_| wrong_target_set())?,
    })
}

fn wrong_target_set() -> Error {
    Error::WrongForm {
        member: "targets",
        expected: "a non-empty set of targets",
    }
}

fn ids(strings: Vec<String>, expected: &'static str) -> Result<Vec<OpId>, Error> {
    let ids: Vec<_> = strings
        .iter()
        .map(|id| named(id, "parents", expected))
        .collect::<Result<_, _>>()?;
    if !ids.windows(2).all(|pair| pair[0] < pair[1]) {
        return Err(Error::WrongForm {
            member: "parents",
            expected,
        });
    }
    Ok(ids)
}

fn named<T: FromStr>(text: &str, member: &'static str, expected: &'static str) -> Result<T, Error> {
    text.parse()
        .map_err(|_| Error::WrongForm { member, expected })
}
