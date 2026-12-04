//! The projection of an entity's log (storage spec 7.5, SDD 6.1): a pure
//! function of the log. Field names and values stay data.

use std::collections::{BTreeMap, BTreeSet};

use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_log::{Log, ObservedConflict};
use trail_op::{EntityType, Timestamp};
use trail_payload::{Assignment, FieldName, Part, PartValue, Payload, Placement, Relation};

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
            payload => {
                if let Some(assignment) = payload.assignment() {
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
    /// The value of `part`; `None` for the placement of an entity that has
    /// none.
    pub fn value_for(&self, part: &Part) -> Option<PartValue> {
        Some(match part {
            Part::Field(field) => PartValue::field(self.fields.get(field)),
            Part::Body => PartValue::Body(self.body.clone()),
            Part::Relation(relation) => PartValue::Relation(self.relations.contains(relation)),
        })
    }

    fn apply(&mut self, assignment: Assignment) {
        match assignment {
            Assignment::UnsetField(field)
            | Assignment::Field {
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
        }
    }
}
