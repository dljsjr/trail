use std::{fmt, marker::PhantomData, str::FromStr};

use serde::{
    Deserialize, Deserializer,
    de::{DeserializeOwned, MapAccess, Visitor, value::MapAccessDeserializer},
};
use trail_id::{EntityId, OpId};
use trail_jcs::{Object, Value};
use trail_op::{EntityType, OpKind, Operation};

use crate::{
    Assignment, Conflict, ConflictPart, Create, Error, Part, Payload, Placement, Relation,
    Resolution, Resolve, Target, payload::ConflictKind,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateWire {
    fields: Object,
    #[serde(default, deserialize_with = "trail_jcs::present")]
    body: Option<String>,
    #[serde(default, deserialize_with = "trail_jcs::present")]
    placement: Option<OnlyObject<PlacementWire>>,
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
    #[serde(default, deserialize_with = "trail_jcs::present")]
    value: Option<Value>,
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
    let bytes = operation.payload.as_bytes();
    Ok(match operation.kind() {
        OpKind::Create => Payload::Create(create(wire(bytes)?, operation.entity_type())?),
        OpKind::SetField => {
            let FieldWire { field, value } = wire(bytes)?;
            Payload::SetField {
                field: named(&field, "field", "a field name")?,
                value,
            }
        }
        OpKind::UnsetField => {
            let UnsetFieldWire { field } = wire(bytes)?;
            Payload::UnsetField {
                field: named(&field, "field", "a field name")?,
            }
        }
        OpKind::SetBody => Payload::SetBody(wire::<BodyWire>(bytes)?.body),
        OpKind::AddRelation => Payload::AddRelation(relation(wire(bytes)?)?),
        OpKind::RemoveRelation => Payload::RemoveRelation(relation(wire(bytes)?)?),
        OpKind::Conflict => {
            Payload::Conflict(conflict(wire(bytes)?, operation.subject().entity())?)
        }
        OpKind::Resolve => Payload::Resolve(resolve(wire(bytes)?, operation.subject().entity())?),
    })
}

fn wire<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, Error> {
    serde_json::from_slice(bytes).map_err(|source| trail_jcs::Error::Decode(source).into())
}

fn create(wire: CreateWire, ty: EntityType) -> Result<Create, Error> {
    let fields = wire
        .fields
        .iter()
        .map(|(name, value)| match (name.parse(), value) {
            (Ok(name), value) if *value != Value::Null => Some((name, value.clone())),
            _ => None,
        })
        .collect::<Option<_>>()
        .ok_or(Error::WrongForm {
            member: "fields",
            expected: "an object of field names and values that are not null",
        })?;
    let placement = match (ty, wire.placement) {
        (EntityType::Task, None) => return Err(Error::MissingMember("placement")),
        (EntityType::Task, Some(placement)) => Some(decode_placement(placement.0)?),
        (_, Some(_)) => return Err(Error::ForbiddenMember("placement")),
        (_, None) => None,
    };
    Ok(Create {
        fields,
        body: wire.body.unwrap_or_default(),
        placement,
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
    let targets = targets(named_targets)?;
    let [target] = targets.as_slice() else {
        return Err(Error::WrongForm {
            member: "targets",
            expected: "exactly one target",
        });
    };
    check_own_entity(target.entity, own)?;
    let part = match &target.part {
        Part::Field(name) => ConflictPart::Field(name.clone()),
        Part::Body => ConflictPart::Body,
        Part::Relation(_) => {
            return Err(Error::WrongForm {
                member: "targets",
                expected: "a field or the body",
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
    let mut targets = targets(wire.targets)?;
    for target in &targets {
        check_own_entity(target.entity, own)?;
    }
    let resolution = match wire.value {
        None => Resolution::Closes(targets),
        Some(value) => {
            let (Some(Target { entity, part }), true) = (targets.pop(), targets.is_empty()) else {
                return Err(Error::WrongForm {
                    member: "targets",
                    expected: "exactly one target when there is a value",
                });
            };
            Resolution::Sets {
                entity,
                assignment: assignment(part, value)?,
            }
        }
    };
    Ok(Resolve {
        parents,
        resolution,
    })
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

fn assignment(part: Part, value: Value) -> Result<Assignment, Error> {
    let wrong = |expected| Error::WrongForm {
        member: "value",
        expected,
    };
    Ok(match (part, value) {
        (Part::Field(field), value) => Assignment::Field { field, value },
        (Part::Body, Value::String(body)) => Assignment::Body(body),
        (Part::Body, _) => return Err(wrong("a string")),
        (Part::Relation(relation), Value::Bool(held)) => Assignment::Relation { relation, held },
        (Part::Relation(_), _) => return Err(wrong("true or false")),
    })
}

fn targets(wires: Vec<OnlyObject<TargetWire>>) -> Result<Vec<Target>, Error> {
    let wrong = || Error::WrongForm {
        member: "targets",
        expected: "a non-empty set of targets",
    };
    // Canonical target objects sort first by the ID, then by the ASCII part name.
    if wires.is_empty()
        || !wires
            .windows(2)
            .all(|pair| (&pair[0].0.entity, &pair[0].0.part) < (&pair[1].0.entity, &pair[1].0.part))
    {
        return Err(wrong());
    }
    wires
        .into_iter()
        .map(|OnlyObject(wire)| {
            Ok(Target {
                entity: wire.entity.parse().map_err(|_| wrong())?,
                part: wire.part.parse().map_err(|_| wrong())?,
            })
        })
        .collect()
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
