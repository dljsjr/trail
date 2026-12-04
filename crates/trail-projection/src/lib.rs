//! The projection of an entity's log (storage spec 7.5, SDD 6.1): a pure
//! function of the log. Field names and values stay data.

use std::collections::{BTreeMap, BTreeSet};

use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_log::Log;
use trail_op::EntityType;
use trail_payload::{
    Assignment, Conflict, FieldName, Part, PartValue, Payload, Placement, Relation,
};

#[derive(Debug, Clone, PartialEq)]
pub struct Projection {
    pub entity: EntityId,
    pub entity_type: EntityType,
    pub fields: BTreeMap<FieldName, Value>,
    pub body: String,
    pub relations: BTreeSet<Relation>,
    pub placement: Option<Placement>,
    pub open_conflicts: Vec<OpenConflict>,
    pub created_at: Option<u64>,
    pub updated_at: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenConflict {
    pub id: OpId,
    pub conflict: Conflict,
}

/// Applies the entries of `log` in log order (storage spec §7.5).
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
            Payload::Conflict(conflict) => projection.open_conflicts.push(OpenConflict {
                id: entry.record().id(),
                conflict: conflict.clone(),
            }),
            payload => {
                if let Some(assignment) = payload.assignment() {
                    projection.apply(assignment);
                }
            }
        }
    }
    projection
        .open_conflicts
        .retain(|open| !resolved.contains(&open.id));
    projection
}

impl Projection {
    /// The value of `part`; `None` for the placement of an entity that has
    /// none.
    pub fn value_for(&self, part: &Part) -> Option<PartValue> {
        Some(match part {
            Part::Field(field) => PartValue::field(self.fields.get(field)),
            Part::Body => PartValue::Body(self.body.clone()),
            Part::Relation(relation) => PartValue::Relation(self.relations.contains(relation)),
            Part::Placement => PartValue::Placement(self.placement.clone()?),
        })
    }

    fn apply(&mut self, assignment: Assignment) {
        match assignment {
            Assignment::Field {
                field,
                value: Value::Null,
            } => {
                self.fields.remove(&field);
            }
            Assignment::Field { field, value } => {
                self.fields.insert(field, value);
            }
            Assignment::Body(body) => self.body = body,
            Assignment::Relation {
                relation,
                held: true,
            } => {
                self.relations.insert(relation);
            }
            Assignment::Relation {
                relation,
                held: false,
            } => {
                self.relations.remove(&relation);
            }
            Assignment::Placement(placement) => self.placement = Some(placement),
        }
    }
}
