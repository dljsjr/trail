use std::collections::BTreeMap;

use trail_entity::Task;
use trail_id::EntityId;
use trail_list_index::Index;
use trail_object_id::ObjectId;
use trail_op::EntityType;
use trail_schema::Schema;
use trail_store::{Head, LogChange};

use crate::state::read_stored;

use super::index::{identity_row, task_row};

pub(super) struct ChangedTask {
    pub log_id: ObjectId,
    pub task: Task,
}

pub(super) fn index(
    head: &Head<'_>,
    base: ObjectId,
    schema: &Schema,
    index: &mut Index,
) -> Option<BTreeMap<EntityId, ChangedTask>> {
    let changes = head.changed_since(base)?;
    let mut tasks = BTreeMap::new();
    for change in changes {
        let entity = change.entity();
        let LogChange { ty, location } = change;
        let stored = location.read().ok()?;
        match ty {
            EntityType::Identity => {
                let identity = read_stored(schema, stored, trail_entity::identity).ok()?;
                index
                    .identities
                    .insert(entity, identity_row(&identity.entity));
            }
            EntityType::Project => {
                let project = read_stored(schema, stored, trail_entity::project).ok()?;
                index
                    .projects
                    .insert(entity, project.entity.key.to_string());
            }
            EntityType::Task => {
                let log_id = stored.object_id();
                let task = read_stored(schema, stored, trail_entity::task).ok()?.entity;
                index.tasks.insert(entity, task_row(schema, &task));
                tasks.insert(entity, ChangedTask { log_id, task });
            }
        }
    }
    Some(tasks)
}
