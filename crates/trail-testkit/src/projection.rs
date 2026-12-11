//! An untyped field projection for tests of stored history and merge order.

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

use trail_id::EntityId;
use trail_jcs::Value;
use trail_log::{Log, OpenConflict};
use trail_op::{EntityType, Timestamp};
use trail_payload::{FieldName, Part, PartValueRef, Payload, Relation, TaskLocation, field_name};

#[derive(Debug, Clone, PartialEq)]
pub struct Projection {
    pub entity: EntityId,
    pub entity_type: EntityType,
    pub fields: BTreeMap<FieldName, Value>,
    pub body: String,
    pub relations: BTreeSet<Relation>,
    pub parent: Option<EntityId>,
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
        body: log.body().to_owned(),
        relations: log.relations(),
        parent: None,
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
                if let Some(location) = &create.location {
                    if let Some(kind) = location.legacy_kind() {
                        projection
                            .fields
                            .insert(field_name!("kind"), Value::String(kind.to_owned()));
                    }
                    projection.parent = Some(TaskLocation::parent(location));
                }
            }
            Payload::SetField { field, value } => {
                projection.fields.insert(field.clone(), value.clone());
            }
            Payload::UnsetField { field } => {
                projection.fields.remove(field);
            }
            Payload::Move(parent) => projection.parent = Some(*parent),
            _ => {}
        }
    }
    projection
}

impl Projection {
    pub fn value_for(&self, part: &Part) -> Option<PartValueRef<'_>> {
        Some(match part {
            Part::Field(field) => PartValueRef::Field(self.fields.get(field).map(Cow::Borrowed)),
            Part::Body => PartValueRef::Body(&self.body),
            Part::Relation(relation) => PartValueRef::Relation(self.relations.contains(relation)),
            Part::Parent => PartValueRef::Parent(self.parent?),
        })
    }
}
