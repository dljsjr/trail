use std::{
    collections::BTreeMap,
    fmt::{self, Display, Formatter},
    sync::Arc,
};

use trail_id::EntityId;
use trail_payload::RelationType;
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
    OpenSubtask {
        parent: RuleTask,
        subtask: RuleTask,
    },
    OpenBlocker {
        task: RuleTask,
        blocker: RuleTask,
    },
    Cycle {
        relation: RelationType,
        tasks: Arc<[RuleTask]>,
    },
}

impl RuleConflict {
    pub fn participants(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.tasks().map(|task| task.id)
    }

    fn tasks(&self) -> impl Iterator<Item = &RuleTask> {
        let (first, second, group) = match self {
            Self::OpenSubtask { parent, subtask } => (Some(parent), Some(subtask), &[][..]),
            Self::OpenBlocker { task, blocker } => (
                Some(task),
                (task.id != blocker.id).then_some(blocker),
                &[][..],
            ),
            Self::Cycle { tasks, .. } => (None, None, tasks.as_ref()),
        };
        [first, second].into_iter().flatten().chain(group)
    }

    fn sort_prefix(&self) -> (u8, Option<&RelationType>) {
        match self {
            Self::OpenSubtask { .. } => (0, None),
            Self::OpenBlocker { .. } => (1, None),
            Self::Cycle { relation, .. } => (2, Some(relation)),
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
            Self::Cycle { relation, tasks } => {
                write!(f, "A `{relation}` cycle includes ")?;
                for (index, task) in tasks.iter().enumerate() {
                    if index != 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "`{}`", task.key)?;
                }
                f.write_str(".")
            }
        }
    }
}

pub(crate) fn involves(violation: &Violation, mut includes: impl FnMut(EntityId) -> bool) -> bool {
    match violation {
        Violation::OpenSubtask { parent, subtask } => includes(*parent) || includes(*subtask),
        Violation::OpenBlocker { task, blocker } => includes(*task) || includes(*blocker),
        Violation::Cycle { tasks, .. } => tasks.iter().copied().any(includes),
    }
}

pub(crate) fn labeled(
    violations: impl IntoIterator<Item = Violation>,
    keys: &BTreeMap<EntityId, impl AsRef<str>>,
) -> Result<BTreeMap<EntityId, Vec<RuleConflict>>, Error> {
    let label = |id| -> Result<RuleTask, Error> {
        let key = keys.get(&id).ok_or(Error::Unnamed(id))?.as_ref().to_owned();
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
                Violation::Cycle { relation, tasks } => {
                    let mut tasks = tasks
                        .into_iter()
                        .map(label)
                        .collect::<Result<Vec<_>, _>>()?;
                    tasks.sort_by(|a, b| a.key.cmp(&b.key));
                    RuleConflict::Cycle {
                        relation,
                        tasks: tasks.into(),
                    }
                }
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    labeled.sort_by(|a, b| {
        a.sort_prefix().cmp(&b.sort_prefix()).then_with(|| {
            a.tasks()
                .map(|task| &task.key)
                .cmp(b.tasks().map(|task| &task.key))
        })
    });
    let mut by_task = BTreeMap::<_, Vec<_>>::new();
    for conflict in labeled {
        for id in conflict.participants() {
            by_task.entry(id).or_default().push(conflict.clone());
        }
    }
    Ok(by_task)
}
