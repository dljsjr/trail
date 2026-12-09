use std::collections::{BTreeMap, BTreeSet};

use trail_id::{EntityId, OpId};
use trail_jcs::{Object, Value, canonicalize_object};
use trail_op::{CanonicalObject, ChangeKind};

use crate::{
    Assignment, Conflict, Create, FieldName, Part, Placement, Relation, Resolve, Target,
    payload::ConflictKind,
};

pub fn encode_create(create: Create) -> Result<CanonicalObject, trail_op::Error> {
    let fields: BTreeMap<_, _> = create
        .fields
        .into_iter()
        .map(|(field, value)| (field.as_str().to_owned(), value))
        .collect();
    let mut members = vec![("fields", Value::Object(fields.into()))];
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
) -> Result<(ChangeKind, CanonicalObject), trail_op::Error> {
    Ok(match assignment {
        Assignment::Field { field, value } => {
            (ChangeKind::SetField, encode_set_field(field, value)?)
        }
        Assignment::UnsetField(field) => (ChangeKind::UnsetField, encode_unset_field(&field)?),
        Assignment::Body(body) => (ChangeKind::SetBody, encode_set_body(body)?),
        Assignment::Relation { relation, present } => (
            if present {
                ChangeKind::AddRelation
            } else {
                ChangeKind::RemoveRelation
            },
            encode_relation(relation)?,
        ),
    })
}

/// A `conflict` of kind `concurrent`: the parts of a log that its heads
/// `parents` set differently since `base`.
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
        ("targets", target_set(&[target])?),
        (
            "metadata",
            Value::Object(object([("base", Value::String(conflict.base.to_string()))])),
        ),
    ]))
}

pub fn encode_resolve(resolve: &Resolve) -> Result<CanonicalObject, trail_op::Error> {
    encode_object(object([
        ("parents", id_set(&resolve.parents)),
        ("targets", target_set(&resolve.targets)?),
    ]))
}

/// Ids as a set: sorted and without duplicates, so that equal sets have equal
/// bytes. Their text form sorts as their canonical bytes do.
fn id_set(ids: &[OpId]) -> Value {
    let ids: BTreeSet<String> = ids.iter().map(OpId::to_string).collect();
    Value::Array(ids.into_iter().map(Value::String).collect())
}

/// Targets as a set, sorted by their canonical bytes.
fn target_set(targets: &[Target]) -> Result<Value, trail_jcs::Error> {
    let targets: BTreeMap<Vec<u8>, Value> = targets
        .iter()
        .map(|target| {
            let target = object([
                ("entity", Value::String(target.entity.to_string())),
                ("part", Value::String(target.part.to_string())),
            ]);
            Ok((canonicalize_object(&target)?, Value::Object(target)))
        })
        .collect::<Result<_, trail_jcs::Error>>()?;
    Ok(Value::Array(targets.into_values().collect()))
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

/// An object of `members`, whose names the caller keeps distinct.
fn object<'a>(members: impl IntoIterator<Item = (&'a str, Value)>) -> Object {
    let members: BTreeMap<_, _> = members
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect();
    members.into()
}

fn encode_object(value: Object) -> Result<CanonicalObject, trail_op::Error> {
    CanonicalObject::try_from(value)
}
