use std::collections::BTreeMap;

use trail_id::EntityId;
use trail_schema::Schema;

use crate::{RuleRow, Violation, acyclic_relations, graph::Graph, open_subtask};

/// The whole-board passes, before reports were limited to selected tasks.
pub(super) fn whole_board(schema: &Schema, rows: &BTreeMap<EntityId, RuleRow>) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut graphs = acyclic_relations(schema).map(|relation| (relation, Graph::default()));
    for (&id, row) in rows {
        if let Some(parent) = row.parent
            && rows
                .get(&parent)
                .is_some_and(|parent| open_subtask(schema, &parent.status, &row.status))
        {
            violations.push(Violation::OpenSubtask {
                parent,
                subtask: id,
            });
        }
        if let Some(parent) = row.parent
            && rows.get(&parent).is_some_and(|row| row.parent.is_some())
        {
            violations.push(Violation::NestedSubtask {
                parent,
                subtask: id,
            });
        }
        if schema.needs_resolved_blockers(&row.status, row.resolution.as_ref()) {
            for &blocker in row
                .relations
                .get(schema.blocker_relation())
                .into_iter()
                .flatten()
            {
                if rows
                    .get(&blocker)
                    .is_some_and(|blocker| !schema.is_closed(&blocker.status))
                {
                    violations.push(Violation::OpenBlocker { task: id, blocker });
                }
            }
        }
        for (relation, graph) in &mut graphs {
            for &peer in row.relations.get(*relation).into_iter().flatten() {
                graph.add_edge(id, peer);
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
    violations
}
