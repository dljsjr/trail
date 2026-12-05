//! Workflow facts about typed tasks, independent of who changed them.

use trail_entity::Task;
use trail_id::EntityId;
use trail_schema::Schema;

#[derive(Debug, PartialEq, Eq)]
pub enum Violation {
    OpenSubtask { parent: EntityId, subtask: EntityId },
}

pub fn open_subtask(schema: &Schema, parent: &Task, child: &Task) -> bool {
    schema.is_closed(&parent.status) && !schema.is_closed(&child.status)
}

/// Reports current violations without attributing them to any change.
pub fn active<'a, E>(
    schema: &Schema,
    tasks: impl IntoIterator<Item = &'a Task>,
    mut task_at: impl FnMut(EntityId) -> Result<&'a Task, E>,
) -> Result<Vec<Violation>, E> {
    let mut violations = Vec::new();
    for task in tasks {
        if let Some(parent) = task.placement.parent
            && open_subtask(schema, task_at(parent)?, task)
        {
            violations.push(Violation::OpenSubtask {
                parent,
                subtask: task.id,
            });
        }
    }
    Ok(violations)
}
