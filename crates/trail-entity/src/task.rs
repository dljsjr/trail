use std::collections::{BTreeMap, BTreeSet};

use trail_id::EntityId;
use trail_jcs::{Value, canonical_string};
use trail_log::{ConflictValues, ObservedConflict, OpenConflict, Values};
use trail_one_line::Title;
use trail_op::{EntityType, OrderedRecords, Timestamp};
use trail_payload::RelationType;
use trail_schema::{
    CheckedLog, LogError, Schema, TaskData, TaskPriority, TaskResolution, TaskStatus, TypedLog,
};

use crate::Entity;

pub use trail_schema::TaskPlacement as Placement;

#[derive(Debug, Clone, PartialEq)]
pub enum CheckedField {
    Value(Value),
    Identity(EntityId),
}

pub type TaskConflict = OpenConflict<CheckedField>;

#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub id: EntityId,
    pub placement: Placement,
    pub title: Title,
    pub status: TaskStatus,
    pub priority: TaskPriority,
    pub resolution: Option<TaskResolution>,
    pub assignee: EntityId,
    pub reporter: EntityId,
    pub legacy_keys: Option<Vec<String>>,
    pub body: String,
    pub relations: BTreeMap<RelationType, BTreeSet<EntityId>>,
    pub conflicts: Vec<TaskConflict>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Entity for Task {
    type Fields = TaskData;
    const KIND: EntityType = EntityType::Task;

    fn read_log(
        schema: &Schema,
        entity: EntityId,
        records: OrderedRecords,
    ) -> Result<CheckedLog<TaskData>, LogError> {
        schema.read_task_log(entity, records)
    }

    fn project(log: TypedLog<'_, TaskData>) -> Self {
        Self::from_log(log)
    }
}

impl Task {
    /// Projects the task whose placement and fields were read with this history.
    pub fn from_log(checked: TypedLog<'_, TaskData>) -> Self {
        let task = checked.fields();
        let fields = &task.fields;
        let log = checked.log();
        let mut relations = BTreeMap::<_, BTreeSet<_>>::new();
        for relation in log.relations() {
            relations
                .entry(relation.relation)
                .or_default()
                .insert(relation.peer);
        }
        Self {
            id: log.entity(),
            placement: task.placement.clone(),
            title: fields.title.clone(),
            status: fields.status.clone(),
            priority: fields.priority.clone(),
            resolution: fields.resolution.clone(),
            assignee: fields.assignee,
            reporter: fields.reporter,
            legacy_keys: fields.legacy_keys.clone(),
            body: log.body().to_owned(),
            relations,
            conflicts: log
                .open_conflicts()
                .map(|open| checked_conflict(&checked, open))
                .collect(),
            created_at: log.created_at(),
            updated_at: log.updated_at(),
        }
    }
}

fn checked_conflict(checked: &TypedLog<'_, TaskData>, open: ObservedConflict<'_>) -> TaskConflict {
    let values = match &open.display.values {
        ConflictValues::Field { name, values } => {
            let base = checked.identity_value(open.base().record().id(), name);
            let mut ids = BTreeMap::new();
            if trail_schema::fields::is_identity_reference(EntityType::Task, name) {
                for parent in open.parents() {
                    if let Some(id) = checked.identity_value(parent.record().id(), name) {
                        ids.insert(Some(canonical_string(&id.to_string())), id);
                    }
                }
            }
            let field = |value: &Option<Value>, id: Option<EntityId>| {
                id.map(CheckedField::Identity)
                    .or_else(|| value.clone().map(CheckedField::Value))
            };
            ConflictValues::Field {
                name: name.clone(),
                values: Values {
                    base: field(&values.base, base),
                    sides: values
                        .sides
                        .map_ref(|key, value| field(value, ids.get(key).copied())),
                },
            }
        }
        ConflictValues::Body(values) => ConflictValues::Body(values.clone()),
    };
    OpenConflict {
        id: open.display.id,
        base_rank: open.display.base_rank,
        values,
    }
}
