use std::collections::BTreeMap;

use trail_entity::Task;
use trail_id::EntityId;
use trail_schema::Schema;
use trail_views::State;

use crate::Error;

#[derive(Debug, thiserror::Error)]
pub enum RuleRefusal {
    #[error("Task `{parent}` can't be complete while subtask `{subtask}` is open")]
    OpenSubtask { parent: String, subtask: String },
}

impl RuleRefusal {
    pub fn repair(&self) -> String {
        match self {
            Self::OpenSubtask { subtask, .. } => format!("Complete `{subtask}` first."),
        }
    }
}

/// The new violations, by task whose change introduced one.
pub(crate) fn introduced(
    schema: &Schema,
    before: &State,
    staged: &BTreeMap<EntityId, Task>,
) -> Result<BTreeMap<EntityId, RuleRefusal>, Error> {
    let closed = |task: &Task| schema.is_closed(&task.status);
    let mut open_subtasks = BTreeMap::new();
    for subtask in before.tasks() {
        let subtask = staged.get(&subtask.id).unwrap_or(subtask);
        if let Some(parent) = subtask.placement.parent
            && !closed(subtask)
            && staged.get(&parent).is_some_and(closed)
            && !before.task(parent).is_some_and(|read| closed(&read.entity))
        {
            open_subtasks.entry(parent).or_insert(subtask.id);
        }
    }
    if open_subtasks.is_empty() {
        return Ok(BTreeMap::new());
    }
    let keys = before.task_keys()?;
    open_subtasks
        .into_iter()
        .map(|(parent, subtask)| {
            Ok((
                parent,
                RuleRefusal::OpenSubtask {
                    parent: keys.get(&parent).ok_or(Error::Unlisted(parent))?.clone(),
                    subtask: keys.get(&subtask).ok_or(Error::Unlisted(subtask))?.clone(),
                },
            ))
        })
        .collect()
}
