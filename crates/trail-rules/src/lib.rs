//! Workflow facts about typed tasks, independent of who changed them.

use std::collections::BTreeSet;

use trail_entity::Task;
use trail_id::EntityId;
use trail_payload::RelationType;
use trail_schema::Schema;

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

pub fn open_subtask(schema: &Schema, parent: &Task, child: &Task) -> bool {
    schema.is_closed(&parent.status) && !schema.is_closed(&child.status)
}

/// The blockers that must be closed for a task in this state.
pub fn required_blockers<'a>(schema: &Schema, task: &'a Task) -> Option<&'a BTreeSet<EntityId>> {
    if schema.needs_resolved_blockers(&task.status, task.resolution.as_ref()) {
        task.relations.get(schema.blocker_relation())
    } else {
        None
    }
}

pub fn open_blockers<'a, E>(
    schema: &Schema,
    task: &Task,
    mut task_at: impl FnMut(EntityId) -> Result<&'a Task, E>,
) -> Result<Vec<EntityId>, E> {
    let mut open = Vec::new();
    for &blocker in required_blockers(schema, task).into_iter().flatten() {
        if !schema.is_closed(&task_at(blocker)?.status) {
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
    tasks: impl IntoIterator<Item = &'a Task>,
    mut task_at: impl FnMut(EntityId) -> Result<&'a Task, E>,
) -> Result<Vec<Violation>, E> {
    let mut violations = Vec::new();
    let mut graphs = acyclic_relations(schema).map(|relation| (relation, Graph::default()));
    for task in tasks {
        if let Some(parent) = task.placement.parent
            && open_subtask(schema, task_at(parent)?, task)
        {
            violations.push(Violation::OpenSubtask {
                parent,
                subtask: task.id,
            });
        }
        for blocker in open_blockers(schema, task, &mut task_at)? {
            violations.push(Violation::OpenBlocker {
                task: task.id,
                blocker,
            });
        }
        for (relation, graph) in &mut graphs {
            for &peer in task.relations.get(*relation).into_iter().flatten() {
                graph.add_edge(task.id, peer);
            }
        }
    }
    for (relation, graph) in graphs {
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
