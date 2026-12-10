use std::collections::BTreeSet;

use trail_entity::Task;
use trail_id::EntityId;
use trail_keys::DisplayKeys;
use trail_payload::RelationType;
use trail_schema::{Schema, TaskStatus};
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

enum Violation {
    OpenSubtask {
        parent: EntityId,
        subtask: EntityId,
    },
    ClosedParent {
        parent: EntityId,
        subtask: EntityId,
    },
    NewSubtask {
        parent: EntityId,
    },
    OpenBlocker {
        task: EntityId,
        blocker: EntityId,
    },
    ReopenedBlocker {
        task: EntityId,
        blocker: EntityId,
    },
    Cycle {
        task: EntityId,
        peer: EntityId,
        relation: RelationType,
    },
}

impl Violation {
    fn refusal(
        self,
        schema: &Schema,
        key: impl Fn(EntityId) -> Result<String, Error>,
    ) -> Result<RuleRefusal, Error> {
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
                resume_status: schema.pickup_status().clone(),
            },
            Self::Cycle {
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

/// The first rule refusal introduced by this one proposed change.
pub(crate) fn introduced(
    schema: &Schema,
    before: &State,
    changed: &Task,
) -> Result<Option<RuleRefusal>, Error> {
    let proposal = Proposal {
        schema,
        before,
        changed,
    };
    let Some(violation) = proposal.first_violation()? else {
        return Ok(None);
    };
    let entries = before.key_entries()?;
    let display = DisplayKeys::new(&entries);
    violation
        .refusal(schema, |id| {
            let entry = entries
                .iter()
                .find(|entry| entry.id == id)
                .ok_or(Error::Unlisted(id))?;
            Ok(display.key_for(entry))
        })
        .map(Some)
}

struct Proposal<'a> {
    schema: &'a Schema,
    before: &'a State,
    changed: &'a Task,
}

impl Proposal<'_> {
    fn first_violation(&self) -> Result<Option<Violation>, Error> {
        let tasks = self
            .before
            .tasks()
            .filter(|task| task.id != self.changed.id)
            .chain(std::iter::once(self.changed));
        for task in tasks {
            if let Some(violation) = self.check_parent(task)? {
                return Ok(Some(violation));
            }
            if let Some(violation) = self.check_blockers(task)? {
                return Ok(Some(violation));
            }
        }
        self.check_cycles()
    }

    fn previous(&self, id: EntityId) -> Option<&Task> {
        self.before.task(id).map(|read| &read.entity)
    }

    fn task(&self, id: EntityId) -> Result<&Task, Error> {
        if id == self.changed.id {
            Ok(self.changed)
        } else {
            self.previous(id).ok_or(Error::Unlisted(id))
        }
    }

    fn closed(&self, task: &Task) -> bool {
        self.schema.is_closed(&task.status)
    }

    fn check_parent(&self, child: &Task) -> Result<Option<Violation>, Error> {
        let Some(parent) = child.placement.parent else {
            return Ok(None);
        };
        let subtask = child.id;
        if parent != self.changed.id && subtask != self.changed.id {
            return Ok(None);
        }
        if !trail_rules::open_subtask(self.schema, &self.task(parent)?.status, &child.status) {
            return Ok(None);
        }
        if parent == self.changed.id && !self.previous(parent).is_some_and(|task| self.closed(task))
        {
            return Ok(Some(Violation::OpenSubtask { parent, subtask }));
        }
        Ok(match self.previous(subtask) {
            None => Some(Violation::NewSubtask { parent }),
            Some(previous_child) if self.closed(previous_child) => {
                Some(Violation::ClosedParent { parent, subtask })
            }
            Some(_) => None,
        })
    }

    fn check_blockers(&self, blocked: &Task) -> Result<Option<Violation>, Error> {
        let task = blocked.id;
        let changed = self.changed.id;
        let previous = self.previous(changed);
        let reopened = previous.is_some_and(|old| self.closed(old)) && !self.closed(self.changed);
        if task != changed {
            return Ok((reopened
                && trail_rules::required_blockers(self.schema, blocked)
                    .is_some_and(|peers| peers.contains(&changed)))
            .then_some(Violation::ReopenedBlocker {
                task,
                blocker: changed,
            }));
        }
        let old_blockers =
            previous.and_then(|old| trail_rules::required_blockers(self.schema, old));
        for blocker in trail_rules::open_blockers(self.schema, blocked, |id| {
            self.task(id).map(|peer| &peer.status)
        })? {
            if !old_blockers.is_some_and(|peers| peers.contains(&blocker)) {
                return Ok(Some(Violation::OpenBlocker { task, blocker }));
            }
            if blocker == changed && reopened {
                return Ok(Some(Violation::ReopenedBlocker { task, blocker }));
            }
        }
        Ok(None)
    }

    fn check_cycles(&self) -> Result<Option<Violation>, Error> {
        let changed = self.changed.id;
        let Some(previous) = self.previous(changed) else {
            // A new task can only link to existing tasks. Its ID has no incoming edges.
            return Ok(None);
        };
        for relation in trail_rules::acyclic_relations(self.schema) {
            let old_peers = previous.relations.get(relation);
            for &peer in self.changed.relations.get(relation).into_iter().flatten() {
                if old_peers.is_some_and(|peers| peers.contains(&peer)) {
                    continue;
                }
                if self.reaches(peer, changed, relation)? {
                    return Ok(Some(Violation::Cycle {
                        task: changed,
                        peer,
                        relation: relation.clone(),
                    }));
                }
            }
        }
        Ok(None)
    }

    fn reaches(
        &self,
        start: EntityId,
        goal: EntityId,
        relation: &RelationType,
    ) -> Result<bool, Error> {
        let mut visited = BTreeSet::new();
        let mut pending = vec![start];
        while let Some(id) = pending.pop() {
            if id == goal {
                return Ok(true);
            }
            if visited.insert(id)
                && let Some(peers) = self.task(id)?.relations.get(relation)
            {
                pending.extend(peers);
            }
        }
        Ok(false)
    }
}
