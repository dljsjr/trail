use std::collections::{BTreeMap, BTreeSet};

use trail_id::{EntityId, OpId};
use trail_jcs::{Object, Value, canonicalize_object};
use trail_op::{CanonicalObject, OpKind};

use crate::{
    Assignment, Conflict, Create, FieldName, Part, PartValue, Placement, Relation, Resolution,
    Resolve, Target, payload::ConflictKind,
};

pub fn encode_create(create: Create) -> Result<CanonicalObject, trail_op::Error> {
    let fields = Object::new(
        create
            .fields
            .into_iter()
            .map(|(field, value)| (field.as_str().to_owned(), value)),
    )
    .expect("field names in a map are unique");
    let mut members = vec![("fields", Value::Object(fields))];
    if !create.body.is_empty() {
        members.push(("body", Value::String(create.body)));
    }
    if let Some(placement) = create.placement {
        members.push(("placement", placement.into()));
    }
    encode_object(object(members))
}

pub fn encode_set_field(
    field: FieldName,
    value: Value,
) -> Result<CanonicalObject, trail_op::Error> {
    encode_object(object([
        ("field", Value::String(field.as_str().into())),
        ("value", value),
    ]))
}

pub fn encode_unset_field(field: &FieldName) -> Result<CanonicalObject, trail_op::Error> {
    encode_object(object([("field", Value::String(field.as_str().into()))]))
}

pub fn encode_assignment(
    assignment: Assignment,
) -> Result<(OpKind, CanonicalObject), trail_op::Error> {
    Ok(match assignment {
        Assignment::Field { field, value } => (OpKind::SetField, encode_set_field(field, value)?),
        Assignment::UnsetField(field) => (OpKind::UnsetField, encode_unset_field(&field)?),
        Assignment::Body(body) => (OpKind::SetBody, encode_set_body(body)?),
        Assignment::Relation { relation, held } => (
            if held {
                OpKind::AddRelation
            } else {
                OpKind::RemoveRelation
            },
            encode_relation(relation)?,
        ),
    })
}

/// A `conflict` of kind `concurrent` (storage spec 4.9, 12.5): the parts of
/// a log that its heads `parents` set differently since `base`.
pub fn encode_concurrent_conflict(
    entity: EntityId,
    conflict: &Conflict,
) -> Result<CanonicalObject, trail_op::Error> {
    let target = Target {
        entity,
        part: Part::from(&conflict.part),
    };
    encode_object(object([
        (
            "kind",
            Value::String(ConflictKind::Concurrent.as_str().into()),
        ),
        ("parents", id_set(&conflict.parents)),
        ("targets", target_set(&[target])),
        (
            "metadata",
            Value::Object(object([("base", Value::String(conflict.base.to_string()))])),
        ),
    ]))
}

/// A `resolve` (storage spec 4.10).
pub fn encode_resolve(resolve: &Resolve) -> Result<CanonicalObject, trail_op::Error> {
    let (targets, value) = match &resolve.resolution {
        Resolution::Closes(targets) => (target_set(targets), None),
        Resolution::Sets { entity, assignment } => {
            let target = Target {
                entity: *entity,
                part: assignment.part(),
            };
            let value = Value::from(PartValue::from(assignment.clone()));
            (target_set(&[target]), Some(value))
        }
    };
    let mut members = vec![("parents", id_set(&resolve.parents)), ("targets", targets)];
    members.extend(value.map(|value| ("value", value)));
    encode_object(object(members))
}

/// Ids as a set (storage spec 3.1 rule 3). Their text form sorts as their
/// canonical bytes do.
fn id_set(ids: &[OpId]) -> Value {
    let ids: BTreeSet<String> = ids.iter().map(OpId::to_string).collect();
    Value::Array(ids.into_iter().map(Value::String).collect())
}

/// Targets as a set, sorted by their canonical bytes.
fn target_set(targets: &[Target]) -> Value {
    let targets: BTreeMap<Vec<u8>, Value> = targets
        .iter()
        .map(|target| {
            let target = object([
                ("entity", Value::String(target.entity.to_string())),
                ("part", Value::String(target.part.to_string())),
            ]);
            let bytes = canonicalize_object(&target).expect("a target is not deep");
            (bytes, Value::Object(target))
        })
        .collect();
    Value::Array(targets.into_values().collect())
}

pub fn encode_set_body(body: String) -> Result<CanonicalObject, trail_op::Error> {
    encode_object(object([("body", Value::String(body))]))
}

pub fn encode_relation(relation: Relation) -> Result<CanonicalObject, trail_op::Error> {
    encode_object(object([
        ("relation", Value::String(relation.relation.to_string())),
        ("peer", Value::String(relation.peer.to_string())),
    ]))
}

impl From<Placement> for Value {
    fn from(placement: Placement) -> Self {
        let mut members = vec![
            ("kind", Value::String(placement.kind)),
            ("project", Value::String(placement.project.to_string())),
        ];
        if let Some(parent) = placement.parent {
            members.push(("parent", Value::String(parent.to_string())));
        }
        Value::Object(object(members))
    }
}

fn object<'a>(members: impl IntoIterator<Item = (&'a str, Value)>) -> Object {
    Object::new(
        members
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value)),
    )
    .expect("payload object keys are unique")
}

fn encode_object(value: Object) -> Result<CanonicalObject, trail_op::Error> {
    CanonicalObject::try_from(&value)
}
