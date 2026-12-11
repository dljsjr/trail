use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use trail_id::EntityId;
use trail_schema::Schema;

use crate::{Edge, Query, RuleRow, Violation};

/// Parent and blocker violations that involve any selected task.
pub fn active_pairs<Q: Query>(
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
    let blocking = schema.blocker_relation();
    for id in selected {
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
        if closed {
            for subtask in query.edges_in(id, Edge::Parent)? {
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
    Ok(subtasks
        .into_iter()
        .map(|(parent, subtask)| Violation::OpenSubtask { parent, subtask })
        .chain(
            blocked
                .into_iter()
                .map(|(task, blocker)| Violation::OpenBlocker { task, blocker }),
        )
        .collect())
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
}

#[cfg(test)]
mod tests;
