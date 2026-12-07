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
        self.blockers
            .filter(|_| schema.needs_resolved_blockers(self.status, self.resolution))
    }
}

pub fn open_subtask(schema: &Schema, parent: &Task, child: &Task) -> bool {
    subtask_open(schema, &parent.status, &child.status)
}

fn subtask_open(schema: &Schema, parent: &TaskStatus, child: &TaskStatus) -> bool {
    schema.is_closed(parent) && !schema.is_closed(child)
}

/// The blockers that must be closed for a task in this state.
pub fn required_blockers<'a>(schema: &Schema, task: &'a Task) -> Option<&'a BTreeSet<EntityId>> {
    TaskFacts::of(schema, task).required_blockers(schema)
}

pub fn open_blockers<'a, E>(
    schema: &Schema,
    task: &Task,
    mut task_at: impl FnMut(EntityId) -> Result<&'a Task, E>,
) -> Result<Vec<EntityId>, E> {
    blockers_open(schema, required_blockers(schema, task), |id| {
        task_at(id).map(|task| &task.status)
    })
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

pub fn acyclic_relations(schema: &Schema) -> [&RelationType; 2] {
    [schema.blocker_relation(), schema.dependency_relation()]
}

/// Reports current violations without attributing them to any change.
pub fn active<'a, E>(
    schema: &Schema,
    tasks: impl IntoIterator<Item = TaskFacts<'a>>,
    mut task_at: impl FnMut(EntityId) -> Result<TaskFacts<'a>, E>,
) -> Result<Vec<Violation>, E> {
    let mut violations = Vec::new();
    let mut blockers = Graph::default();
    let mut dependencies = Graph::default();
    for task in tasks {
        if let Some(parent) = task.parent
            && subtask_open(schema, task_at(parent)?.status, task.status)
        {
            violations.push(Violation::OpenSubtask {
                parent,
                subtask: task.id,
            });
        }
        for blocker in blockers_open(schema, task.required_blockers(schema), |id| {
            task_at(id).map(|facts| facts.status)
        })? {
            violations.push(Violation::OpenBlocker {
                task: task.id,
                blocker,
            });
        }
        for (graph, peers) in [
            (&mut blockers, task.blockers),
            (&mut dependencies, task.dependencies),
        ] {
            for &peer in peers.into_iter().flatten() {
                graph.add_edge(task.id, peer);
            }
        }
    }
    for (relation, graph) in [
        (schema.blocker_relation(), blockers),
        (schema.dependency_relation(), dependencies),
    ] {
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
    Ok(violations)
}
