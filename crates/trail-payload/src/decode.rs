use trail_id::{EntityId, OpId};
use trail_jcs::{Object, Value, canonicalize_object, parse_canonical};
use trail_name_grammar::TypeName;
use trail_op::{EntityType, OpKind, Operation};

use crate::{
    Assignment, Conflict, ConflictKind, Create, Error, Part, Payload, Placement, Relation,
    Resolution, Resolve, Target, members,
};

pub fn decode(operation: &Operation) -> Result<Payload, Error> {
    let Value::Object(object) =
        parse_canonical(operation.payload.as_bytes()).expect("a canonical object parses")
    else {
        unreachable!("a canonical object is an object")
    };
    match operation.kind {
        OpKind::Create => {
            members::only(&object, &["fields", "body", "placement"])?;
            Ok(Payload::Create(create(&object, &operation.entity_type)?))
        }
        OpKind::SetField => {
            members::only(&object, &["field", "value"])?;
            Ok(Payload::SetField {
                field: members::parsed(&object, "field", "a field name")?,
                value: members::required(&object, "value")?.clone(),
            })
        }
        OpKind::SetBody => {
            members::only(&object, &["body"])?;
            Ok(Payload::SetBody(
                members::string(&object, "body")?.to_owned(),
            ))
        }
        OpKind::AddRelation => Ok(Payload::AddRelation(relation(&object)?)),
        OpKind::RemoveRelation => Ok(Payload::RemoveRelation(relation(&object)?)),
        OpKind::Move => {
            members::only(&object, &["placement"])?;
            if operation.entity_type != EntityType::Task {
                return Err(Error::NoPlacement);
            }
            Ok(Payload::Move(placement(members::object(
                &object,
                "placement",
            )?)?))
        }
        OpKind::Conflict => {
            members::only(&object, &["kind", "parents", "targets", "metadata"])?;
            Ok(Payload::Conflict(conflict(&object, operation.entity)?))
        }
        OpKind::Resolve => {
            members::only(&object, &["parents", "targets", "value"])?;
            Ok(Payload::Resolve(resolve(
                &object,
                operation.entity,
                &operation.entity_type,
            )?))
        }
    }
}

fn create(object: &Object, entity_type: &EntityType) -> Result<Create, Error> {
    let fields = members::object(object, "fields")?;
    let fields = fields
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
    let body = match object.get("body") {
        None => String::new(),
        Some(_) => members::string(object, "body")?.to_owned(),
    };
    let placement = match (entity_type, object.get("placement")) {
        (EntityType::Task, None) => return Err(Error::MissingMember("placement")),
        (EntityType::Task, Some(_)) => Some(placement(members::object(object, "placement")?)?),
        (_, Some(_)) => return Err(Error::ForbiddenMember("placement")),
        (_, None) => None,
    };
    Ok(Create {
        fields,
        body,
        placement,
    })
}

fn relation(object: &Object) -> Result<Relation, Error> {
    members::only(object, &["relation", "peer"])?;
    Ok(Relation {
        relation: members::parsed(object, "relation", "a relation type")?,
        peer: members::parsed(object, "peer", "an ID")?,
    })
}

fn placement(object: &Object) -> Result<Placement, Error> {
    members::only(object, &["kind", "parent", "project"])?;
    Ok(Placement {
        kind: members::string(object, "kind")?.to_owned(),
        parent: members::nullable(object, "parent", "an ID or null")?,
        project: members::parsed(object, "project", "an ID")?,
    })
}

fn conflict(object: &Object, own: Option<EntityId>) -> Result<Conflict, Error> {
    let kind: TypeName = members::parsed(object, "kind", "a conflict kind")?;
    let parents = members::set::<OpId>(object, "parents", "a non-empty set of IDs")?;
    if parents.is_empty() {
        return Err(Error::WrongForm {
            member: "parents",
            expected: "a non-empty set of IDs",
        });
    }
    let targets = targets(object)?;
    let metadata = members::object(object, "metadata")?;
    let kind = match kind.as_str() {
        "concurrent" => {
            members::only(metadata, &["base"])?;
            let [target] = targets.as_slice() else {
                return Err(Error::WrongForm {
                    member: "targets",
                    expected: "exactly one target",
                });
            };
            check_own_entity(target.entity, own)?;
            ConflictKind::Concurrent {
                base: members::parsed(metadata, "base", "an ID")?,
            }
        }
        "rule" => ConflictKind::Rule {
            rule: members::string(metadata, "rule")?.to_owned(),
        },
        _ => ConflictKind::Other {
            kind,
            metadata: metadata.clone(),
        },
    };
    Ok(Conflict {
        kind,
        parents,
        targets,
    })
}

fn resolve(
    object: &Object,
    own: Option<EntityId>,
    entity_type: &EntityType,
) -> Result<Resolve, Error> {
    let parents = members::set(object, "parents", "a set of IDs")?;
    let mut targets = targets(object)?;
    let resolution = match object.get("value") {
        None => Resolution::Closes(targets),
        Some(value) => {
            let (Some(Target { entity, part }), true) = (targets.pop(), targets.is_empty()) else {
                return Err(Error::WrongForm {
                    member: "targets",
                    expected: "exactly one target when there is a value",
                });
            };
            check_own_entity(entity, own)?;
            Resolution::Sets {
                entity,
                assignment: assignment(part, value, entity_type)?,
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

/// The value that a resolve gives to `part`, which must suit the part
/// (storage spec 4.10).
fn assignment(part: Part, value: &Value, entity_type: &EntityType) -> Result<Assignment, Error> {
    let wrong = |expected| Error::WrongForm {
        member: "value",
        expected,
    };
    Ok(match (part, value) {
        (Part::Field(field), value) => Assignment::Field {
            field,
            value: value.clone(),
        },
        (Part::Body, Value::String(body)) => Assignment::Body(body.clone()),
        (Part::Body, _) => return Err(wrong("a string")),
        (Part::Relation(relation), Value::Bool(held)) => Assignment::Relation {
            relation,
            held: *held,
        },
        (Part::Relation(_), _) => return Err(wrong("true or false")),
        (Part::Placement, _) if *entity_type != EntityType::Task => {
            return Err(Error::NoPlacement);
        }
        (Part::Placement, value) => {
            Assignment::Placement(placement(members::object_value(value, "value")?)?)
        }
    })
}

/// A non-empty set of targets, sorted by their canonical bytes (storage spec
/// 4.9). A target of the wrong form makes the whole member wrong.
fn targets(object: &Object) -> Result<Vec<Target>, Error> {
    let wrong = || Error::WrongForm {
        member: "targets",
        expected: "a non-empty set of targets",
    };
    let Value::Array(items) = members::required(object, "targets")? else {
        return Err(wrong());
    };
    let mut targets = Vec::new();
    let mut previous: Option<Vec<u8>> = None;
    for item in items {
        let Value::Object(item) = item else {
            return Err(wrong());
        };
        members::only(item, &["entity", "part"])?;
        let target = Target {
            entity: members::parsed(item, "entity", "an ID").map_err(|_| wrong())?,
            part: members::parsed(item, "part", "a part").map_err(|_| wrong())?,
        };
        let bytes = canonicalize_object(item).expect("a part of a parsed payload is not deeper");
        if previous.as_ref().is_some_and(|previous| *previous >= bytes) {
            return Err(wrong());
        }
        previous = Some(bytes);
        targets.push(target);
    }
    if targets.is_empty() {
        return Err(wrong());
    }
    Ok(targets)
}
