use std::collections::{BTreeMap, BTreeSet};

use trail_id::EntityId;
use trail_log::{Log, OpenConflict};
use trail_one_line::Title;
use trail_op::Timestamp;
use trail_payload::{AssignmentRef, RelationType};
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
        let (body, relations) = contents(log);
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
            body,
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

fn contents(log: &Log) -> (String, BTreeMap<RelationType, BTreeSet<EntityId>>) {
    let mut body = "";
    let mut relations = BTreeMap::<_, BTreeSet<_>>::new();
    for entry in log.entries() {
        let payload = entry.payload();
        if let Some(value) = payload.body_value() {
            body = value;
        }
        if let Some(AssignmentRef::Relation { relation, present }) = payload.assignment_ref() {
            if present {
                relations
                    .entry(relation.relation.clone())
                    .or_default()
                    .insert(relation.peer);
            } else if let Some(peers) = relations.get_mut(&relation.relation) {
                peers.remove(&relation.peer);
                if peers.is_empty() {
                    relations.remove(&relation.relation);
                }
            }
        }
    }
    (body.to_owned(), relations)
}
