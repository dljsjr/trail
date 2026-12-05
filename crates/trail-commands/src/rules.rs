use std::collections::{BTreeMap, BTreeSet};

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
    #[error("Task `{task}` has an open blocker, `{blocker}`")]
    OpenBlocker { task: String, blocker: String },
    #[error("Task `{blocker}` can't be open while it blocks `{task}`")]
    ReopenedBlocker { task: String, blocker: String },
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
            Self::ReopenedBlocker { task, .. } => {
                format!("Move `{task}` back to `IN PROGRESS` or remove the blocker link.")
            }
        }
    }
}

enum Violation {
    OpenSubtask { parent: EntityId, subtask: EntityId },
    ClosedParent { parent: EntityId, subtask: EntityId },
    NewSubtask { parent: EntityId },
    OpenBlocker { task: EntityId, blocker: EntityId },
    ReopenedBlocker { task: EntityId, blocker: EntityId },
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
            Self::OpenBlocker { task, blocker } => RuleRefusal::OpenBlocker {
                task: key(task)?,
                blocker: key(blocker)?,
            },
            Self::ReopenedBlocker { task, blocker } => RuleRefusal::ReopenedBlocker {
                task: key(task)?,
                blocker: key(blocker)?,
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
    let proposal = Proposal {
        schema,
        before,
        staged,
    };
    let mut violations = BTreeMap::new();
    for task in proposal.tasks() {
        proposal.check_parent(task, &mut violations);
        proposal.check_blockers(task, &mut violations);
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

struct Proposal<'a> {
    schema: &'a Schema,
    before: &'a State,
    staged: &'a BTreeMap<EntityId, Task>,
}

impl Proposal<'_> {
    fn tasks(&self) -> impl Iterator<Item = &Task> {
        self.before
            .tasks()
            .filter(|task| !self.staged.contains_key(&task.id))
            .chain(self.staged.values())
    }

    fn previous(&self, id: EntityId) -> Option<&Task> {
        self.before.task(id).map(|read| &read.entity)
    }

    fn task(&self, id: EntityId) -> Option<&Task> {
        self.staged.get(&id).or_else(|| self.previous(id))
    }

    fn closed(&self, task: &Task) -> bool {
        self.schema.is_closed(&task.status)
    }

    fn check_parent(&self, child: &Task, violations: &mut BTreeMap<EntityId, Violation>) {
        let Some(parent) = child.placement.parent else {
            return;
        };
        if self.closed(child) || !self.task(parent).is_some_and(|task| self.closed(task)) {
            return;
        }
        let subtask = child.id;
        if !self.previous(parent).is_some_and(|task| self.closed(task)) {
            violations
                .entry(parent)
                .or_insert(Violation::OpenSubtask { parent, subtask });
        }
        match self.previous(subtask) {
            None => {
                violations
                    .entry(subtask)
                    .or_insert(Violation::NewSubtask { parent });
            }
            Some(previous_child) if self.closed(previous_child) => {
                violations
                    .entry(subtask)
                    .or_insert(Violation::ClosedParent { parent, subtask });
            }
            Some(_) => {}
        }
    }

    fn required_blockers<'a>(&self, task: &'a Task) -> Option<&'a BTreeSet<EntityId>> {
        if self
            .schema
            .needs_resolved_blockers(&task.status, task.resolution.as_ref())
        {
            task.relations.get(self.schema.blocker_relation())
        } else {
            None
        }
    }

    fn check_blockers(&self, blocked: &Task, violations: &mut BTreeMap<EntityId, Violation>) {
        let Some(blockers) = self.required_blockers(blocked) else {
            return;
        };
        let task = blocked.id;
        let old_blockers = self
            .previous(task)
            .and_then(|old| self.required_blockers(old));
        for &blocker in blockers {
            if !self.task(blocker).is_some_and(|peer| !self.closed(peer)) {
                continue;
            }
            if !old_blockers.is_some_and(|peers| peers.contains(&blocker)) {
                violations
                    .entry(task)
                    .or_insert(Violation::OpenBlocker { task, blocker });
            }
            if self.previous(blocker).is_some_and(|peer| self.closed(peer)) {
                violations
                    .entry(blocker)
                    .or_insert(Violation::ReopenedBlocker { task, blocker });
            }
        }
    }
}
