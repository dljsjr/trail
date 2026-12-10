//! Workflow facts about typed tasks, independent of who changed them.

use std::collections::BTreeSet;

use trail_entity::Task;
use trail_id::EntityId;
use trail_payload::RelationType;
use trail_schema::{Schema, TaskResolution, TaskStatus};

mod graph;

use graph::Graph;

#[derive(Debug, PartialEq, Eq)]
pub enum Violation {
    OpenSubtask {
        parent: EntityId,
        subtask: EntityId,
    },
    OpenBlocker {
        task: EntityId,
        blocker: EntityId,
    },
    Cycle {
        relation: RelationType,
        tasks: Vec<EntityId>,
    },
}

/// What active rules need about a task, without its text or history.
#[derive(Clone, Copy)]
pub struct TaskFacts<'a> {
    pub id: EntityId,
    pub parent: Option<EntityId>,
    pub status: &'a TaskStatus,
    pub resolution: Option<&'a TaskResolution>,
    pub blockers: Option<&'a BTreeSet<EntityId>>,
    pub dependencies: Option<&'a BTreeSet<EntityId>>,
}

impl<'a> TaskFacts<'a> {
    pub fn of(schema: &Schema, task: &'a Task) -> Self {
        Self {
            id: task.id,
            parent: task.placement.parent,
            status: &task.status,
            resolution: task.resolution.as_ref(),
            blockers: task.relations.get(schema.blocker_relation()),
            dependencies: task.relations.get(schema.dependency_relation()),
        }
    }

    fn required_blockers(self, schema: &Schema) -> Option<&'a BTreeSet<EntityId>> {
        needing_closed(schema, self.status, self.resolution, self.blockers)
    }
}

pub fn open_subtask(schema: &Schema, parent: &TaskStatus, child: &TaskStatus) -> bool {
    schema.is_closed(parent) && !schema.is_closed(child)
}

/// The blockers that must be closed for a task in this state.
pub fn required_blockers<'a>(schema: &Schema, task: &'a Task) -> Option<&'a BTreeSet<EntityId>> {
    needing_closed(
        schema,
        &task.status,
        task.resolution.as_ref(),
        task.relations.get(schema.blocker_relation()),
    )
}

fn needing_closed<'a>(
    schema: &Schema,
    status: &TaskStatus,
    resolution: Option<&TaskResolution>,
    blockers: Option<&'a BTreeSet<EntityId>>,
) -> Option<&'a BTreeSet<EntityId>> {
    blockers.filter(|_| schema.needs_resolved_blockers(status, resolution))
}

pub fn open_blockers<'a, E>(
    schema: &Schema,
    task: &Task,
    status_at: impl FnMut(EntityId) -> Result<&'a TaskStatus, E>,
) -> Result<Vec<EntityId>, E> {
    blockers_open(schema, required_blockers(schema, task), status_at)
}

fn blockers_open<'a, E>(
    schema: &Schema,
    blockers: Option<&BTreeSet<EntityId>>,
    mut status_at: impl FnMut(EntityId) -> Result<&'a TaskStatus, E>,
) -> Result<Vec<EntityId>, E> {
    let mut open = Vec::new();
    for &blocker in blockers.into_iter().flatten() {
        if !schema.is_closed(status_at(blocker)?) {
            open.push(blocker);
        }
    }
    Ok(open)
}

type RelationPeers = for<'a> fn(TaskFacts<'a>) -> Option<&'a BTreeSet<EntityId>>;

fn acyclic_roles(schema: &Schema) -> [(&RelationType, RelationPeers); 2] {
    [
        (schema.blocker_relation(), |task| task.blockers),
        (schema.dependency_relation(), |task| task.dependencies),
    ]
}

pub fn acyclic_relations(schema: &Schema) -> [&RelationType; 2] {
    acyclic_roles(schema).map(|(relation, _)| relation)
}

/// Reports current violations without attributing them to any change.
pub fn active<'a>(
    schema: &Schema,
    tasks: impl IntoIterator<Item = TaskFacts<'a>>,
    mut status_at: impl FnMut(EntityId) -> Option<&'a TaskStatus>,
) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut graphs =
        acyclic_roles(schema).map(|(relation, peers)| (relation, peers, Graph::default()));
    for task in tasks {
        if let Some(parent) = task.parent
            && status_at(parent).is_some_and(|status| open_subtask(schema, status, task.status))
        {
            violations.push(Violation::OpenSubtask {
                parent,
                subtask: task.id,
            });
        }
        for &blocker in task.required_blockers(schema).into_iter().flatten() {
            if status_at(blocker).is_some_and(|status| !schema.is_closed(status)) {
                violations.push(Violation::OpenBlocker {
                    task: task.id,
                    blocker,
                });
            }
        }
        for (_, peers, graph) in &mut graphs {
            for &peer in peers(task).into_iter().flatten() {
                graph.add_edge(task.id, peer);
            }
        }
    }
    for (relation, _, graph) in graphs {
        violations.extend(
            graph
                .cyclic_components()
                .into_iter()
                .map(|tasks| Violation::Cycle {
                    relation: relation.clone(),
                    tasks,
                }),
        );
    }
    violations
}
