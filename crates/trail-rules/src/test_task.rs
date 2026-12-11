use std::collections::BTreeMap;

use trail_entity::{Placement, Task};
use trail_id::EntityId;
use trail_schema::{Schema, UNASSIGNED};

use crate::{Edge, Query, RuleRow};

pub(super) fn id(seed: u8) -> EntityId {
    EntityId::from_bytes([seed; 32])
}

pub(super) fn task(schema: &Schema, number: u8, status: &str) -> Task {
    Task {
        id: id(number),
        placement: Placement {
            project: id(0),
            kind: schema.default_task_kind(false).clone(),
            parent: None,
        },
        title: "Task".parse().unwrap(),
        status: schema.stored_task_status(status).unwrap().clone(),
        priority: schema.default_task_priority().clone(),
        resolution: None,
        assignee: UNASSIGNED,
        reporter: id(0),
        legacy_keys: None,
        body: String::new(),
        relations: BTreeMap::new(),
        conflicts: Vec::new(),
        created_at: 0_u64.try_into().unwrap(),
        updated_at: 0_u64.try_into().unwrap(),
    }
}

pub(super) fn row(task: Task) -> RuleRow {
    RuleRow {
        status: task.status,
        resolution: task.resolution,
        parent: task.placement.parent,
        relations: task.relations,
    }
}

pub(super) struct Known<'a> {
    pub rows: BTreeMap<EntityId, Option<RuleRow>>,
    pub incoming: Vec<(EntityId, Edge<'a>, Vec<EntityId>)>,
}

impl Query for Known<'_> {
    type Error = &'static str;

    fn row(&self, target: EntityId) -> Result<Option<RuleRow>, Self::Error> {
        self.rows
            .get(&target)
            .cloned()
            .ok_or("Read an unrelated task or a later edge")
    }

    fn edges_in(&self, target: EntityId, edge: Edge<'_>) -> Result<Vec<EntityId>, Self::Error> {
        self.incoming
            .iter()
            .find(|(id, kind, _)| *id == target && *kind == edge)
            .map(|(_, _, sources)| sources.clone())
            .ok_or("Read an unrelated edge")
    }
}
