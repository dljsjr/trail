use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use trail_cache::{Cache, EdgeKind};
use trail_id::EntityId;
use trail_op::EntityType;
use trail_schema::Schema;
use trail_store::Head;

use super::parents::{Hop, Location, cache_hop, locate};
use crate::Error;

/// Only a changed task can start a new path to a cycle. Its unchanged
/// descendants may also have lost their project.
pub fn newly_divergent(
    before: Option<&Head<'_>>,
    after: &Cache<'_>,
    changed: &BTreeSet<EntityId>,
) -> Result<usize, Error> {
    let mut old_parents = BTreeMap::new();
    let mut checked = BTreeSet::new();
    let mut count = 0;
    for &task in changed {
        if checked.contains(&task)
            || !matches!(
                locate(task, |id| cache_hop(after, id))?,
                Location::Divergent(_)
            )
        {
            continue;
        }
        let mut descendants = vec![task];
        while let Some(id) = descendants.pop() {
            if !checked.insert(id) {
                continue;
            }
            descendants.extend(after.edges_in(id, EdgeKind::Parent));
            if let Some(before) = before
                && was_divergent(before, after.schema(), id, &mut old_parents)?
            {
                continue;
            }
            count += 1;
        }
    }
    Ok(count)
}

fn was_divergent(
    before: &Head<'_>,
    schema: &Schema,
    task: EntityId,
    old_parents: &mut BTreeMap<EntityId, Option<EntityId>>,
) -> Result<bool, Error> {
    let location = locate(task, |id| {
        let parent = match old_parents.entry(id) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => *entry.insert(read_old_parent(before, schema, id)?),
        };
        // Only the cycle matters here. A project and a missing reference
        // both end a chain.
        Ok::<_, Error>(parent.map_or(Hop::Missing, Hop::Task))
    })?;
    Ok(matches!(location, Location::Divergent(_)))
}

fn read_old_parent(
    head: &Head<'_>,
    schema: &Schema,
    id: EntityId,
) -> Result<Option<EntityId>, Error> {
    let Some(log) = head.log_location(EntityType::Task, id)? else {
        return Ok(None);
    };
    let (id, records) = log.read()?.into_parts();
    Ok(Some(trail_entity::task(schema, id, records)?.entity.parent))
}
