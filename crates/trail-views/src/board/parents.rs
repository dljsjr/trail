use std::{collections::BTreeMap, fmt, sync::Arc};

use trail_cache::Cache;
use trail_id::EntityId;
use trail_op::EntityType;

use super::{PinnedBoard, lookup::read_task};
use crate::Error;

/// The tasks in a cycle, excluding tasks whose parent chain just reaches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParentCycle {
    first: EntityId,
    rest: Arc<[EntityId]>,
}

impl ParentCycle {
    pub fn tasks(&self) -> impl Iterator<Item = EntityId> + '_ {
        std::iter::once(self.first).chain(self.rest.iter().copied())
    }

    pub fn first(&self) -> EntityId {
        self.first
    }
}

impl fmt::Display for ParentCycle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "This task has no project: its parents form a cycle through {}",
            self.first
        )?;
        match self.rest.as_ref() {
            [] => (),
            [second] => write!(f, " and {second}")?,
            [middle @ .., last] => {
                for id in middle {
                    write!(f, ", {id}")?;
                }
                write!(f, ", and {last}")?;
            }
        }
        f.write_str(".")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Location {
    Project(EntityId),
    Divergent(ParentCycle),
    Missing,
}

impl Location {
    pub(super) fn project(&self) -> Option<EntityId> {
        match *self {
            Self::Project(id) => Some(id),
            _ => None,
        }
    }
}

pub(super) enum Hop {
    Project,
    Task(EntityId),
    Missing,
}

pub(super) fn locate<E>(
    mut parent: EntityId,
    mut hop: impl FnMut(EntityId) -> Result<Hop, E>,
) -> Result<Location, E> {
    let mut seen = BTreeMap::new();
    loop {
        if let Some(&level) = seen.get(&parent) {
            let mut cycle = seen
                .into_iter()
                .filter_map(|(id, depth)| (depth >= level).then_some(id));
            let first = cycle.next().unwrap_or(parent);
            return Ok(Location::Divergent(ParentCycle {
                first,
                rest: cycle.collect(),
            }));
        }
        match hop(parent)? {
            Hop::Project => return Ok(Location::Project(parent)),
            Hop::Missing => return Ok(Location::Missing),
            Hop::Task(next) => {
                seen.insert(parent, seen.len());
                parent = next;
            }
        }
    }
}

/// Raw parents from a scan or staged rows so their logs need not be read twice.
pub(super) type Parents = BTreeMap<EntityId, EntityId>;

impl PinnedBoard<'_> {
    pub fn parent_type(&self, id: EntityId) -> Option<EntityType> {
        self.cache.entity_type(id)
    }

    pub fn task_project(&self, parent: EntityId) -> Result<Option<EntityId>, Error> {
        Ok(self.location(parent, &Parents::new())?.project())
    }

    pub(super) fn location(&self, parent: EntityId, rows: &Parents) -> Result<Location, Error> {
        locate(parent, |id| {
            if let Some(&parent) = rows.get(&id) {
                return Ok(Hop::Task(parent));
            }
            cache_hop(&self.cache, id)
        })
    }
}

pub(super) fn cache_hop(cache: &Cache<'_>, id: EntityId) -> Result<Hop, Error> {
    match cache.entity_type(id) {
        Some(EntityType::Project) => Ok(Hop::Project),
        Some(EntityType::Task) => {
            let row = read_task(cache, id)?.ok_or(trail_cache::Doubt)?;
            Ok(Hop::Task(row.parent))
        }
        _ => Ok(Hop::Missing),
    }
}
