use trail_entity::Task;
use trail_id::EntityId;
use trail_payload::RelationType;
use trail_schema::Schema;

use crate::{Edge, Query, cycle::introduced_cycle, open_subtask};

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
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
    NestedSubtask {
        task: EntityId,
        parent: EntityId,
    },
    OwnParent {
        task: EntityId,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Project(EntityId),
    Task(EntityId),
}

impl Destination {
    pub fn id(self) -> EntityId {
        match self {
            Self::Project(id) | Self::Task(id) => id,
        }
    }
}

/// The moved task first, then the children carried to its new task parent.
/// The guard for a complete parent runs against the staged batch.
pub fn plan_move<Q: Query>(
    before: &Q,
    task: EntityId,
    destination: Destination,
) -> Result<Result<Vec<EntityId>, Refusal>, Q::Error> {
    let mut moving = vec![task];
    if let Destination::Task(parent) = destination {
        if task == parent {
            return Ok(Err(Refusal::OwnParent { task }));
        }
        if before.row(parent)?.is_some_and(|row| row.parent.is_some()) {
            return Ok(Err(Refusal::NestedSubtask { task, parent }));
        }
        if before.row(task)?.and_then(|row| row.parent) != Some(parent) {
            moving.extend(before.edges_in(task, Edge::Parent)?);
        }
    }
    Ok(Ok(moving))
}

pub fn introduced<Q: Query>(
    schema: &Schema,
    before: &Q,
    after: &impl Query<Error = Q::Error>,
    changed: &Task,
) -> Result<Option<Refusal>, Q::Error> {
    let previous = before.row(changed.id)?;
    let was_closed = previous
        .as_ref()
        .is_some_and(|row| schema.is_closed(&row.status));
    let closed = schema.is_closed(&changed.status);
    // Report violations on other tasks first, in the order of their IDs.
    if closed && !was_closed {
        for subtask in after.edges_in(changed.id, Edge::Parent)? {
            if subtask != changed.id
                && after
                    .row(subtask)?
                    .is_some_and(|row| open_subtask(schema, &changed.status, &row.status))
            {
                return Ok(Some(Refusal::OpenSubtask {
                    parent: changed.id,
                    subtask,
                }));
            }
        }
    }
    let reopened = was_closed && !closed;
    let blocking = schema.blocker_relation();
    if reopened {
        for task in after.edges_in(changed.id, Edge::Relation(blocking))? {
            if task != changed.id
                && after.row(task)?.is_some_and(|row| {
                    schema.needs_resolved_blockers(&row.status, row.resolution.as_ref())
                })
            {
                return Ok(Some(Refusal::ReopenedBlocker {
                    task,
                    blocker: changed.id,
                }));
            }
        }
    }
    let parent = changed.parent;
    if !closed
        && parent != changed.id
        && (was_closed || previous.as_ref().and_then(|row| row.parent) != Some(parent))
        && after
            .row(parent)?
            .is_some_and(|row| open_subtask(schema, &row.status, &changed.status))
    {
        let refusal = if previous.is_none() {
            Refusal::NewSubtask { parent }
        } else {
            Refusal::ClosedParent {
                parent,
                subtask: changed.id,
            }
        };
        return Ok(Some(refusal));
    }
    if schema.needs_resolved_blockers(&changed.status, changed.resolution.as_ref()) {
        let old = previous
            .as_ref()
            .filter(|row| schema.needs_resolved_blockers(&row.status, row.resolution.as_ref()))
            .and_then(|row| row.relations.get(blocking));
        for &blocker in changed.relations.get(blocking).into_iter().flatten() {
            let retained = old.is_some_and(|peers| peers.contains(&blocker));
            if retained {
                if blocker == changed.id && reopened {
                    return Ok(Some(Refusal::ReopenedBlocker {
                        task: changed.id,
                        blocker,
                    }));
                }
                continue;
            }
            let open = if blocker == changed.id {
                !closed
            } else {
                after
                    .row(blocker)?
                    .is_some_and(|row| !schema.is_closed(&row.status))
            };
            if open {
                return Ok(Some(Refusal::OpenBlocker {
                    task: changed.id,
                    blocker,
                }));
            }
        }
    }
    Ok(
        introduced_cycle(schema, after, changed, previous.as_ref())?.map(|(relation, peer)| {
            Refusal::Cycle {
                task: changed.id,
                peer,
                relation: relation.clone(),
            }
        }),
    )
}

#[cfg(test)]
mod tests;
