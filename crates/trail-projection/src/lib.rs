//! The projection of an entity's log: a pure function of the log. Field names
//! and values stay data.

use std::collections::{BTreeMap, BTreeSet};

use trail_id::EntityId;
use trail_jcs::Value;
use trail_log::{Log, OpenConflict};
use trail_op::{EntityType, Timestamp};
use trail_payload::{FieldName, Part, PartValueRef, Payload, Placement, Relation};

#[derive(Debug, Clone, PartialEq)]
pub struct Projection {
    pub entity: EntityId,
    pub entity_type: EntityType,
    pub fields: BTreeMap<FieldName, Value>,
    pub body: String,
    pub relations: BTreeSet<Relation>,
    pub placement: Option<Placement>,
    pub open_conflicts: Vec<OpenConflict>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// Applies the entries of `log` in log order.
pub fn project(log: &Log) -> Projection {
    let mut projection = Projection {
        entity: log.entity(),
        entity_type: log.entity_type(),
        fields: BTreeMap::new(),
        body: body(log),
        relations: relations(log),
        placement: None,
        open_conflicts: log
            .open_conflicts()
            .map(|conflict| conflict.display.clone())
            .collect(),
        created_at: log.created_at(),
        updated_at: log.updated_at(),
    };
    for entry in log.entries() {
        match entry.payload() {
            Payload::Create(create) => {
                projection.fields = create.fields.clone();
                projection.placement = create.placement.clone();
            }
            Payload::SetField { field, value } => {
                projection.fields.insert(field.clone(), value.clone());
            }
            Payload::UnsetField { field } => {
                projection.fields.remove(field);
            }
            _ => {}
        }
    }
    projection
}

/// The body given by the last entry that sets it.
pub fn body(log: &Log) -> String {
    log.entries()
        .iter()
        .rev()
        .find_map(|entry| entry.payload().body_value())
        .unwrap_or_default()
        .to_owned()
}

/// The relations left after applying the relation changes in log order.
pub fn relations(log: &Log) -> BTreeSet<Relation> {
    let mut present = BTreeSet::new();
    for entry in log.entries() {
        match entry.payload() {
            Payload::AddRelation(relation) => {
                present.insert(relation.clone());
            }
            Payload::RemoveRelation(relation) => {
                present.remove(relation);
            }
            _ => {}
        }
    }
    present
}

impl Projection {
    pub fn value_for(&self, part: &Part) -> PartValueRef<'_> {
        match part {
            Part::Field(field) => PartValueRef::Field(self.fields.get(field)),
            Part::Body => PartValueRef::Body(&self.body),
            Part::Relation(relation) => PartValueRef::Relation(self.relations.contains(relation)),
        }
    }
}
