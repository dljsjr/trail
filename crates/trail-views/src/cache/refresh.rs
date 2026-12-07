use std::collections::{BTreeMap, BTreeSet};

use trail_entity::{Read, Task};
use trail_id::EntityId;
use trail_list_index::Index;
use trail_object_id::ObjectId;
use trail_op::EntityType;
use trail_schema::Schema;
use trail_store::{Head, LogChange};

use crate::state::read_stored;

use super::index::{contains, identity_row, task_row};

pub(super) fn index(
    head: &Head<'_>,
    base: ObjectId,
    schema: &Schema,
    index: &mut Index,
) -> Option<BTreeMap<EntityId, Read<Task>>> {
    let changes = head.changed_since(base)?;
    // A changed log can refer to an addition that has not been replayed yet.
    let changed: BTreeSet<_> = changes.iter().map(|log| (log.ty, log.entity)).collect();
    let mut tasks = BTreeMap::new();
    for LogChange {
        ty,
        entity,
        location,
    } in changes
    {
        let exists = |ty, id| changed.contains(&(ty, id)) || contains(index, ty, id);
        let stored = location.read().ok()?;
        match ty {
            EntityType::Identity => {
                let identity = read_stored(schema, stored, trail_entity::identity, exists).ok()?;
                index
                    .identities
                    .insert(entity, identity_row(&identity.entity));
            }
            EntityType::Project => {
                let project = read_stored(schema, stored, trail_entity::project, exists).ok()?;
                index
                    .projects
                    .insert(entity, project.entity.key.to_string());
            }
            EntityType::Task => {
                let task = read_stored(schema, stored, trail_entity::task, exists).ok()?;
                index.tasks.insert(entity, task_row(schema, &task.entity));
                tasks.insert(entity, task);
            }
        }
    }
    Some(tasks)
}
