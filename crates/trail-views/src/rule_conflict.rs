use std::{
    collections::BTreeMap,
    fmt::{self, Display, Formatter},
};

use trail_id::EntityId;
use trail_rules::Violation;

use crate::Error;

/// A participant in a rule conflict, with its current display key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleTask {
    pub id: EntityId,
    pub key: String,
}

/// A current workflow violation, with the display keys of the tasks involved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleConflict {
    OpenSubtask { parent: RuleTask, subtask: RuleTask },
    OpenBlocker { task: RuleTask, blocker: RuleTask },
}

impl RuleConflict {
    pub fn participants(&self) -> impl Iterator<Item = EntityId> + '_ {
        let (first, second) = match self {
            Self::OpenSubtask { parent, subtask } => (parent.id, subtask.id),
            Self::OpenBlocker { task, blocker } => (task.id, blocker.id),
        };
        [Some(first), (first != second).then_some(second)]
            .into_iter()
            .flatten()
    }

    fn sort_key(&self) -> (u8, [&str; 2]) {
        match self {
            Self::OpenSubtask { parent, subtask } => (0, [&parent.key, &subtask.key]),
            Self::OpenBlocker { task, blocker } => (1, [&task.key, &blocker.key]),
        }
    }
}

impl Display for RuleConflict {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::OpenSubtask { parent, subtask } => write!(
                f,
                "Task `{}` is complete while subtask `{}` is open.",
                parent.key, subtask.key,
            ),
            Self::OpenBlocker { task, blocker } => write!(
                f,
                "Task `{}` has an open blocker, `{}`.",
                task.key, blocker.key,
            ),
        }
    }
}

pub(crate) fn labeled(
    violations: Vec<Violation>,
    keys: &BTreeMap<EntityId, String>,
) -> Result<BTreeMap<EntityId, Vec<RuleConflict>>, Error> {
    let label = |id| -> Result<RuleTask, Error> {
        let key = keys.get(&id).ok_or(Error::Unnamed(id))?.clone();
        Ok(RuleTask { id, key })
    };
    let mut labeled = violations
        .into_iter()
        .map(|violation| {
            Ok(match violation {
                Violation::OpenSubtask { parent, subtask } => RuleConflict::OpenSubtask {
                    parent: label(parent)?,
                    subtask: label(subtask)?,
                },
                Violation::OpenBlocker { task, blocker } => RuleConflict::OpenBlocker {
                    task: label(task)?,
                    blocker: label(blocker)?,
                },
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    labeled.sort_by(|a, b| a.sort_key().cmp(&b.sort_key()));
    let mut by_task = BTreeMap::<_, Vec<_>>::new();
    for conflict in labeled {
        for id in conflict.participants() {
            by_task.entry(id).or_default().push(conflict.clone());
        }
    }
    Ok(by_task)
}
