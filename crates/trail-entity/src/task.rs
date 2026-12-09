use std::collections::{BTreeMap, BTreeSet};

use trail_id::EntityId;
use trail_log::OpenConflict;
use trail_one_line::Title;
use trail_op::Timestamp;
use trail_payload::RelationType;
use trail_schema::{TaskData, TaskPriority, TaskResolution, TaskStatus, TypedLog};

pub use trail_schema::TaskPlacement as Placement;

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
    pub conflicts: Vec<OpenConflict>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Task {
    /// Projects the task whose placement and fields were read with this history.
    pub fn from_log(checked: TypedLog<'_, TaskData>) -> Self {
        let task = checked.fields();
        let fields = &task.fields;
        let log = checked.log();
        let mut relations = BTreeMap::<_, BTreeSet<_>>::new();
        for relation in trail_projection::relations(log) {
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
            body: trail_projection::body(log),
            relations,
            conflicts: log
                .open_conflicts()
                .map(|open| open.display.clone())
                .collect(),
            created_at: log.created_at(),
            updated_at: log.updated_at(),
        }
    }
}
