use std::collections::BTreeMap;

use trail_entity::{Placement, Task};
use trail_id::EntityId;
use trail_schema::{Schema, UNASSIGNED};

use crate::{Query, RuleRow};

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
        relations: task.relations,
    }
}

pub(super) struct Known {
    pub rows: BTreeMap<EntityId, Option<RuleRow>>,
}

impl Query for Known {
    type Error = &'static str;

    fn row(&self, target: EntityId) -> Result<Option<RuleRow>, Self::Error> {
        self.rows
            .get(&target)
            .cloned()
            .ok_or("Read an unrelated task or a later edge")
    }
}
