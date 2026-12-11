use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use trail_id::EntityId;
use trail_payload::RelationType;
use trail_schema::Schema;

use crate::{Edge, Query, RuleRow, Violation, acyclic_relations, graph::Graph};

/// Violations that involve any selected task.
pub fn active<Q: Query>(
    schema: &Schema,
    query: &Q,
    selected: impl IntoIterator<Item = EntityId>,
) -> Result<Vec<Violation>, Q::Error> {
    let mut rows = Rows {
        query,
        known: BTreeMap::new(),
    };
    let mut subtasks = BTreeSet::new();
    let mut blocked = BTreeSet::new();
    let mut nested = BTreeSet::new();
    let blocking = schema.blocker_relation();
    let selected: BTreeSet<_> = selected.into_iter().collect();
    for &id in &selected {
        let Some(row) = rows.get(id)? else {
            continue;
        };
        let parent = row.parent;
        let closed = schema.is_closed(&row.status);
        let blockers: Vec<_> = row
            .relations
            .get(blocking)
            .filter(|_| schema.needs_resolved_blockers(&row.status, row.resolution.as_ref()))
            .into_iter()
            .flatten()
            .copied()
            .collect();
        let children = if closed || parent.is_some() {
            query.edges_in(id, Edge::Parent)?
        } else {
            Vec::new()
        };
        if let Some(parent) = parent {
            if rows.get(parent)?.is_some_and(|row| row.parent.is_some()) {
                nested.insert((parent, id));
            }
            nested.extend(children.iter().map(|&subtask| (id, subtask)));
        }
        if closed {
            for subtask in children {
                if rows
                    .get(subtask)?
                    .is_some_and(|row| !schema.is_closed(&row.status))
                {
                    subtasks.insert((id, subtask));
                }
            }
        } else {
            if let Some(parent) = parent
                && rows
                    .get(parent)?
                    .is_some_and(|row| schema.is_closed(&row.status))
            {
                subtasks.insert((parent, id));
            }
            for task in query.edges_in(id, Edge::Relation(blocking))? {
                if rows.get(task)?.is_some_and(|row| {
                    schema.needs_resolved_blockers(&row.status, row.resolution.as_ref())
                }) {
                    blocked.insert((task, id));
                }
            }
        }
        for blocker in blockers {
            if rows
                .get(blocker)?
                .is_some_and(|row| !schema.is_closed(&row.status))
            {
                blocked.insert((id, blocker));
            }
        }
    }
    let mut violations: Vec<_> = subtasks
        .into_iter()
        .map(|(parent, subtask)| Violation::OpenSubtask { parent, subtask })
        .chain(
            blocked
                .into_iter()
                .map(|(task, blocker)| Violation::OpenBlocker { task, blocker }),
        )
        .collect();
    for relation in acyclic_relations(schema) {
        let graph = rows.graph_from(&selected, relation)?;
        violations.extend(
            graph
                .cyclic_components()
                .into_iter()
                .filter(|tasks| tasks.iter().any(|id| selected.contains(id)))
                .map(|tasks| Violation::Cycle {
                    relation: relation.clone(),
                    tasks,
                }),
        );
    }
    violations.extend(
        nested
            .into_iter()
            .map(|(parent, subtask)| Violation::NestedSubtask { parent, subtask }),
    );
    Ok(violations)
}

struct Rows<'a, Q> {
    query: &'a Q,
    known: BTreeMap<EntityId, Option<RuleRow>>,
}

impl<Q: Query> Rows<'_, Q> {
    fn get(&mut self, id: EntityId) -> Result<Option<&RuleRow>, Q::Error> {
        let row = match self.known.entry(id) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(self.query.row(id)?),
        };
        Ok(row.as_ref())
    }

    fn graph_from(
        &mut self,
        selected: &BTreeSet<EntityId>,
        relation: &RelationType,
    ) -> Result<Graph, Q::Error> {
        let mut graph = Graph::default();
        let mut visited = BTreeSet::new();
        let mut pending: Vec<_> = selected.iter().copied().collect();
        while let Some(from) = pending.pop() {
            if !visited.insert(from) {
                continue;
            }
            if let Some(peers) = self.get(from)?.and_then(|row| row.relations.get(relation)) {
                for &peer in peers {
                    graph.add_edge(from, peer);
                    pending.push(peer);
                }
            }
        }
        Ok(graph)
    }
}

#[cfg(test)]
mod tests;
