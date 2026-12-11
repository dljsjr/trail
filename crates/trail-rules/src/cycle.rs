use std::collections::BTreeSet;

use trail_entity::Task;
use trail_id::EntityId;
use trail_payload::RelationType;
use trail_schema::Schema;

use crate::{Query, RuleRow, acyclic_relations};

/// The first newly added link that would close a cycle.
pub(super) fn introduced_cycle<'a, Q: Query>(
    schema: &'a Schema,
    query: &Q,
    changed: &Task,
    previous: Option<&RuleRow>,
) -> Result<Option<(&'a RelationType, EntityId)>, Q::Error> {
    let Some(previous) = previous else {
        // A new task can only link to existing tasks. Nothing links back to it.
        return Ok(None);
    };
    for relation in acyclic_relations(schema) {
        let Some(peers) = changed.relations.get(relation) else {
            continue;
        };
        let old_peers = previous.relations.get(relation);
        for &peer in peers {
            if !old_peers.is_some_and(|ids| ids.contains(&peer))
                && reaches(query, peer, changed.id, relation)?
            {
                return Ok(Some((relation, peer)));
            }
        }
    }
    Ok(None)
}

fn reaches<Q: Query>(
    query: &Q,
    start: EntityId,
    goal: EntityId,
    relation: &RelationType,
) -> Result<bool, Q::Error> {
    let mut visited = BTreeSet::new();
    let mut pending = vec![start];
    while let Some(id) = pending.pop() {
        if id == goal {
            return Ok(true);
        }
        if visited.insert(id)
            && let Some(peers) = query
                .row(id)?
                .and_then(|mut row| row.relations.remove(relation))
        {
            pending.extend(peers);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests;
