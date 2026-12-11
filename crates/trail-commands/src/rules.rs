use trail_entity::Task;
use trail_id::EntityId;
use trail_payload::RelationType;
use trail_rules::Refusal;
use trail_schema::{Schema, TaskStatus};
use trail_views::{PinnedBoard, RuleTask, StagedBoard};

use crate::Error;

#[derive(Debug, thiserror::Error)]
pub enum RuleRefusal {
    #[error("Can't move {task} under itself")]
    OwnParent { task: RuleTask },
    #[error("Can't move {task} under {parent}, which is itself a subtask")]
    NestedSubtask { task: RuleTask, parent: RuleTask },
    #[error("Task `{parent}` can't be complete while subtask `{subtask}` is open")]
    OpenSubtask { parent: String, subtask: String },
    #[error("Subtask `{subtask}` can't be open while parent `{parent}` is complete")]
    ClosedParent { parent: String, subtask: String },
    #[error("Can't create a subtask under complete parent `{parent}`")]
    NewSubtask { parent: String },
    #[error("Task `{task}` has an open blocker, `{blocker}`")]
    OpenBlocker { task: String, blocker: String },
    #[error("Task `{blocker}` can't be open while it blocks `{task}`")]
    ReopenedBlocker {
        task: String,
        blocker: String,
        resume_status: TaskStatus,
    },
    #[error("Adding `{relation}` from `{task}` to `{peer}` would make a cycle")]
    Cycle {
        task: String,
        peer: String,
        relation: RelationType,
    },
}

impl RuleRefusal {
    pub fn repair(&self) -> String {
        match self {
            Self::OwnParent { .. } | Self::NestedSubtask { .. } => {
                "Move it under a top-level task, or to a project with `--project`.".to_owned()
            }
            Self::OpenSubtask { subtask, .. } => format!("Complete `{subtask}` first."),
            Self::ClosedParent { parent, .. } | Self::NewSubtask { parent } => {
                format!("Reopen `{parent}` first.")
            }
            Self::OpenBlocker { blocker, .. } => {
                format!("Complete `{blocker}` first or remove the blocker link.")
            }
            Self::ReopenedBlocker {
                task,
                resume_status,
                ..
            } => {
                format!(
                    "Move `{task}` back to `{}` or remove the blocker link first.",
                    resume_status.as_str()
                )
            }
            Self::Cycle { relation, .. } => {
                format!("Remove a `{relation}` link in the cycle or leave out this link.")
            }
        }
    }
}

impl RuleRefusal {
    fn labeled(
        violation: Refusal,
        schema: &Schema,
        label: impl Fn(EntityId) -> Result<RuleTask, Error>,
    ) -> Result<RuleRefusal, Error> {
        let key = |id| Ok::<_, Error>(label(id)?.key_or_id().into_owned());
        Ok(match violation {
            Refusal::OwnParent { task } => RuleRefusal::OwnParent { task: label(task)? },
            Refusal::NestedSubtask { task, parent } => RuleRefusal::NestedSubtask {
                task: label(task)?,
                parent: label(parent)?,
            },
            Refusal::OpenSubtask { parent, subtask } => RuleRefusal::OpenSubtask {
                parent: key(parent)?,
                subtask: key(subtask)?,
            },
            Refusal::ClosedParent { parent, subtask } => RuleRefusal::ClosedParent {
                parent: key(parent)?,
                subtask: key(subtask)?,
            },
            Refusal::NewSubtask { parent } => RuleRefusal::NewSubtask {
                parent: key(parent)?,
            },
            Refusal::OpenBlocker { task, blocker } => RuleRefusal::OpenBlocker {
                task: key(task)?,
                blocker: key(blocker)?,
            },
            Refusal::ReopenedBlocker { task, blocker } => RuleRefusal::ReopenedBlocker {
                task: key(task)?,
                blocker: key(blocker)?,
                resume_status: schema.pickup_status().clone(),
            },
            Refusal::Cycle {
                task,
                peer,
                relation,
            } => RuleRefusal::Cycle {
                task: key(task)?,
                peer: key(peer)?,
                relation,
            },
        })
    }
}

pub(crate) fn move_targets(
    schema: &Schema,
    before: &PinnedBoard<'_>,
    id: EntityId,
    destination: trail_rules::Destination,
) -> Result<Vec<EntityId>, Error> {
    match trail_rules::plan_move(before, id, destination)? {
        Ok(targets) => Ok(targets),
        Err(violation) => Err(RuleRefusal::labeled(violation, schema, |id| {
            Ok(RuleTask {
                id,
                key: before.task_key(id)?,
            })
        })?
        .into()),
    }
}

/// Refuses only violations that this planned change would introduce.
pub(crate) fn check(
    schema: &Schema,
    before: &PinnedBoard<'_>,
    after: &StagedBoard<'_, '_>,
    changed: &Task,
) -> Result<(), Error> {
    let Some(violation) = trail_rules::introduced(schema, before, after, changed)? else {
        return Ok(());
    };
    Err(RuleRefusal::labeled(violation, schema, |id| {
        let key = if id == changed.id && !before.contains(trail_op::EntityType::Task, id) {
            after.task_key(changed)?
        } else {
            before.task_key(id)?
        };
        Ok(RuleTask { id, key })
    })?
    .into())
}
