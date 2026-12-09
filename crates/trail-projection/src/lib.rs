//! The projection of an entity's log: a pure function of the log. Field names
//! and values stay data.

use std::collections::{BTreeMap, BTreeSet};

use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_log::{Log, ObservedConflict};
use trail_op::{EntityType, Timestamp};
use trail_payload::{AssignmentRef, FieldName, Part, PartValueRef, Payload, Placement, Relation};

#[derive(Debug, Clone, PartialEq)]
pub struct Projection {
    pub entity: EntityId,
    pub entity_type: EntityType,
    pub fields: BTreeMap<FieldName, Value>,
    pub body: String,
    pub relations: BTreeSet<Relation>,
    pub placement: Option<Placement>,
    pub open_conflicts: Vec<ObservedConflict>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

/// Applies the entries of `log` in log order.
pub fn project(log: &Log) -> Projection {
    let mut projection = Projection {
        entity: log.entity(),
        entity_type: log.entity_type(),
        fields: BTreeMap::new(),
        body: String::new(),
        relations: BTreeSet::new(),
        placement: None,
        open_conflicts: Vec::new(),
        created_at: None,
        updated_at: None,
    };
    let mut resolved = BTreeSet::<OpId>::new();
    for entry in log.entries() {
        resolved.extend(entry.record().resolves().iter().copied());
        let operation = entry.record().operation();
        projection.updated_at = projection.updated_at.max(Some(operation.ts));
        match entry.payload() {
            Payload::Create(create) => {
                projection.created_at = Some(operation.ts);
                projection.fields = create.fields.clone();
                projection.body = create.body.clone();
                projection.placement = create.placement.clone();
            }
            payload => {
                if let Some(assignment) = payload.assignment_ref() {
                    projection.apply(assignment);
                }
            }
        }
    }
    projection.open_conflicts = log
        .conflicts()
        .iter()
        .filter(|conflict| !resolved.contains(&conflict.id))
        .cloned()
        .collect();
    projection
}

impl Projection {
    pub fn value_for(&self, part: &Part) -> PartValueRef<'_> {
        match part {
            Part::Field(field) => PartValueRef::Field(self.fields.get(field)),
            Part::Body => PartValueRef::Body(&self.body),
            Part::Relation(relation) => PartValueRef::Relation(self.relations.contains(relation)),
        }
    }

    fn apply(&mut self, assignment: AssignmentRef<'_>) {
        match assignment {
            AssignmentRef::Field { field, value: None } => {
                self.fields.remove(field);
            }
            AssignmentRef::Field {
                field,
                value: Some(value),
            } => {
                self.fields.insert(field.clone(), value.clone());
            }
            AssignmentRef::Body(body) => self.body = body.to_owned(),
            AssignmentRef::Relation {
                relation,
                present: true,
            } => {
                self.relations.insert(relation.clone());
            }
            AssignmentRef::Relation {
                relation,
                present: false,
            } => {
                self.relations.remove(relation);
            }
        }
    }
}
