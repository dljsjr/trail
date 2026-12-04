use std::collections::BTreeMap;

use trail_backend_gix::{Entry, Git, TREE_MODE};
use trail_id::EntityId;
use trail_layout::{StoreRef, parse_entity_directory, type_directory};
use trail_object_id::ObjectId;
use trail_op::{EntityType, Record};

use crate::{Error, Store, stored_log};

type Locations = BTreeMap<EntityId, ObjectId>;

pub struct Snapshot<'a> {
    pub(crate) backend: &'a Git,
    pub(crate) tip: Option<ObjectId>,
    pub(crate) root: Option<ObjectId>,
    pub(crate) locations: Locations,
    entity_type: EntityType,
}

#[derive(Debug, PartialEq, Eq)]
pub struct StoredLog {
    pub entity: EntityId,
    pub records: Vec<Record>,
}

impl Store {
    pub fn snapshot(&self, ty: EntityType) -> Result<Snapshot<'_>, Error> {
        let tip = self.tip(StoreRef::Entity(ty))?;
        self.snapshot_at(ty, tip)
    }

    pub fn snapshot_at(
        &self,
        ty: EntityType,
        tip: Option<ObjectId>,
    ) -> Result<Snapshot<'_>, Error> {
        let root = tip
            .map(|id| self.backend.commit(id).map(|value| value.tree))
            .transpose()?;
        let locations = match root {
            Some(root) => locations(&self.backend, ty, root)?,
            None => BTreeMap::new(),
        };
        Ok(Snapshot {
            backend: &self.backend,
            tip,
            root,
            locations,
            entity_type: ty,
        })
    }
}

impl Snapshot<'_> {
    pub fn tip(&self) -> Option<ObjectId> {
        self.tip
    }

    /// The log tree ids can be compared without reading the records.
    pub fn locations(&self) -> impl Iterator<Item = (EntityId, ObjectId)> + '_ {
        self.locations.iter().map(|(&id, &tree)| (id, tree))
    }

    pub fn log(&self, entity: EntityId) -> Result<Option<StoredLog>, Error> {
        self.locations
            .get(&entity)
            .map(|&tree| stored_log::read(self.backend, self.entity_type, entity, tree))
            .transpose()
    }

    pub fn logs(&self) -> Result<Vec<StoredLog>, Error> {
        self.locations()
            .map(|(id, tree)| stored_log::read(self.backend, self.entity_type, id, tree))
            .collect()
    }
}

fn locations(backend: &Git, expected: EntityType, root: ObjectId) -> Result<Locations, Error> {
    Ok(changed_logs(backend, expected, None, root)?
        .into_iter()
        .map(|log| (log.entity, log.new))
        .collect())
}

/// A log whose tree in one ref tree isn't the one in another.
pub(crate) struct ChangedLog {
    pub entity: EntityId,
    pub old: Option<ObjectId>,
    pub new: ObjectId,
}

/// The logs of the ref tree `new` that differ from those of `old`, or all of
/// them without `old`. Subtrees that both hold are not read.
pub(crate) fn changed_logs(
    backend: &Git,
    expected: EntityType,
    old: Option<ObjectId>,
    new: ObjectId,
) -> Result<Vec<ChangedLog>, Error> {
    let mut logs = Vec::new();
    if old == Some(new) {
        return Ok(logs);
    }
    for ty in changed_directories(backend, old, new)? {
        type_directory(expected, &ty.name).map_err(|source| match source {
            trail_layout::Error::NewerDirectory(newer) => newer.into(),
            source => Error::Layout { tree: new, source },
        })?;
        for c0 in changed_directories(backend, ty.old, ty.new)? {
            for c1 in changed_directories(backend, c0.old, c0.new)? {
                for leaf in changed_directories(backend, c1.old, c1.new)? {
                    let entity = parse_entity_directory([&c0.name, &c1.name], &leaf.name).map_err(
                        |source| Error::Layout {
                            tree: c1.new,
                            source,
                        },
                    )?;
                    logs.push(ChangedLog {
                        entity,
                        old: leaf.old,
                        new: leaf.new,
                    });
                }
            }
        }
    }
    Ok(logs)
}

/// A directory that a tree holds differently from the tree it is compared
/// with, which holds `old` under the same name.
struct ChangedDirectory {
    name: Vec<u8>,
    old: Option<ObjectId>,
    new: ObjectId,
}

fn changed_directories(
    backend: &Git,
    old: Option<ObjectId>,
    new: ObjectId,
) -> Result<Vec<ChangedDirectory>, Error> {
    let before = old
        .map(|tree| directories(backend, tree))
        .transpose()?
        .unwrap_or_default();
    Ok(directories(backend, new)?
        .into_iter()
        .filter_map(|entry| {
            let old = before
                .binary_search_by(|other| other.name.cmp(&entry.name))
                .ok()
                .map(|position| before[position].id);
            (old != Some(entry.id)).then_some(ChangedDirectory {
                name: entry.name,
                old,
                new: entry.id,
            })
        })
        .collect())
}

pub(crate) fn directories(backend: &Git, tree: ObjectId) -> Result<Vec<Entry>, Error> {
    let entries = backend.tree(tree)?;
    if entries.is_empty() {
        return Err(Error::EmptyTree(tree));
    }
    for entry in &entries {
        if entry.mode != TREE_MODE {
            return Err(Error::TreeMode {
                tree,
                entry: String::from_utf8_lossy(&entry.name).into(),
                mode: entry.mode,
            });
        }
    }
    if entries.windows(2).any(|pair| pair[0].name >= pair[1].name) {
        return Err(Error::TreeOrder(tree));
    }
    Ok(entries)
}
