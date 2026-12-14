use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use trail_cache::{Cache, EdgeKind};
use trail_id::EntityId;
use trail_op::EntityType;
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
            let was_divergent = if let Some(before) = before {
                matches!(
                    locate(id, |id| {
                        let parent = match old_parents.entry(id) {
                            Entry::Occupied(entry) => *entry.get(),
                            Entry::Vacant(entry) => {
                                *entry.insert(read_old_parent(before, after.schema(), id)?)
                            }
                        };
                        // Only the cycle matters here. A project and a missing
                        // reference both end a chain.
                        Ok::<_, Error>(parent.map_or(Hop::Missing, Hop::Task))
                    })?,
                    Location::Divergent(_)
                )
            } else {
                false
            };
            count += usize::from(!was_divergent);
        }
    }
    Ok(count)
}

fn read_old_parent(
    head: &Head<'_>,
    schema: &trail_schema::Schema,
    id: EntityId,
) -> Result<Option<EntityId>, Error> {
    let Some(log) = head.log_location(EntityType::Task, id)? else {
        return Ok(None);
    };
    let (id, records) = log.read()?.into_parts();
    Ok(Some(trail_entity::task(schema, id, records)?.entity.parent))
}
