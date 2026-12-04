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
    #[error("Subtask `{subtask}` can't be open while parent `{parent}` is complete")]
    ClosedParent { parent: String, subtask: String },
    #[error("Can't create a subtask under complete parent `{parent}`")]
    NewSubtask { parent: String },
}

impl RuleRefusal {
    pub fn repair(&self) -> String {
        match self {
            Self::OpenSubtask { subtask, .. } => format!("Complete `{subtask}` first."),
            Self::ClosedParent { parent, .. } | Self::NewSubtask { parent } => {
                format!("Reopen `{parent}` first.")
            }
        }
    }
}

enum Violation {
    OpenSubtask { parent: EntityId, subtask: EntityId },
    ClosedParent { parent: EntityId, subtask: EntityId },
    NewSubtask { parent: EntityId },
}

impl Violation {
    fn refusal(self, keys: &BTreeMap<EntityId, String>) -> Result<RuleRefusal, Error> {
        let key = |id| keys.get(&id).cloned().ok_or(Error::Unlisted(id));
        Ok(match self {
            Self::OpenSubtask { parent, subtask } => RuleRefusal::OpenSubtask {
                parent: key(parent)?,
                subtask: key(subtask)?,
            },
            Self::ClosedParent { parent, subtask } => RuleRefusal::ClosedParent {
                parent: key(parent)?,
                subtask: key(subtask)?,
            },
            Self::NewSubtask { parent } => RuleRefusal::NewSubtask {
                parent: key(parent)?,
            },
        })
    }
}

/// The new violations, by task whose change introduced one.
pub(crate) fn introduced(
    schema: &Schema,
    before: &State,
    staged: &BTreeMap<EntityId, Task>,
) -> Result<BTreeMap<EntityId, RuleRefusal>, Error> {
    let closed = |task: &Task| schema.is_closed(&task.status);
    let previous = |id| before.task(id).map(|read| &read.entity);
    let proposed = |id| staged.get(&id).or_else(|| previous(id));
    let mut violations = BTreeMap::new();
    let tasks = before
        .tasks()
        .filter(|task| !staged.contains_key(&task.id))
        .chain(staged.values());
    for child in tasks {
        let subtask = child.id;
        if let Some(parent) = child.placement.parent
            && !closed(child)
            && proposed(parent).is_some_and(closed)
        {
            if !previous(parent).is_some_and(closed) {
                violations
                    .entry(parent)
                    .or_insert(Violation::OpenSubtask { parent, subtask });
            }
            match previous(subtask) {
                None => {
                    violations
                        .entry(subtask)
                        .or_insert(Violation::NewSubtask { parent });
                }
                Some(previous_child) if closed(previous_child) => {
                    violations
                        .entry(subtask)
                        .or_insert(Violation::ClosedParent { parent, subtask });
                }
                Some(_) => {}
            }
        }
    }
    if violations.is_empty() {
        return Ok(BTreeMap::new());
    }
    let keys = before.task_keys()?;
    violations
        .into_iter()
        .map(|(id, violation)| Ok((id, violation.refusal(&keys)?)))
        .collect()
}
