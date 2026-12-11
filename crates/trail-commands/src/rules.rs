use trail_entity::Task;
use trail_id::EntityId;
use trail_keys::DisplayKeys;
use trail_payload::RelationType;
use trail_rules::Refusal;
use trail_schema::{Schema, TaskStatus};
use trail_views::{PinnedBoard, State};

use crate::Error;

#[derive(Debug, thiserror::Error)]
pub enum RuleRefusal {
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
        key: impl Fn(EntityId) -> Result<String, Error>,
    ) -> Result<RuleRefusal, Error> {
        Ok(match violation {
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

/// Refuses only violations that this planned change would introduce.
pub(crate) fn introduced_cached(
    schema: &Schema,
    before: &PinnedBoard<'_, '_>,
    changed: &Task,
) -> Result<Option<RuleRefusal>, Error> {
    let Some(violation) = trail_rules::introduced(schema, before, changed)? else {
        return Ok(None);
    };
    RuleRefusal::labeled(violation, schema, |id| {
        if id == changed.id {
            Ok(before.display_key_for(id, changed.placement.project)?)
        } else {
            before.task_key(id)?.ok_or(Error::Unlisted(id))
        }
    })
    .map(Some)
}

/// The first rule refusal introduced by this one proposed change.
pub(crate) fn introduced(
    schema: &Schema,
    before: &State,
    changed: &Task,
) -> Result<Option<RuleRefusal>, Error> {
    let violation = match trail_rules::introduced(schema, before, changed) {
        Ok(result) => result,
        Err(never) => match never {},
    };
    let Some(violation) = violation else {
        return Ok(None);
    };
    let entries = before.key_entries();
    let display = DisplayKeys::new(&entries);
    RuleRefusal::labeled(violation, schema, |id| {
        let entry = entries
            .iter()
            .find(|entry| entry.id == id)
            .ok_or(Error::Unlisted(id))?;
        Ok(display.key_for(entry))
    })
    .map(Some)
}
