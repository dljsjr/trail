use std::collections::BTreeMap;

use trail_backend::{Backend, Entry, TREE_MODE};
use trail_id::EntityId;
use trail_layout::{StoreRef, parse_entity_directory, type_directory};
use trail_name::TypeName;
use trail_op::{EntityType, Record};

use crate::{Error, Store, stored_log};

type Locations<I> = BTreeMap<(TypeName, EntityId), I>;

pub struct Snapshot<'a, B: Backend> {
    pub(crate) backend: &'a B,
    pub(crate) tip: Option<B::Id>,
    pub(crate) root: Option<B::Id>,
    pub(crate) locations: Locations<B::Id>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct StoredLog {
    pub entity_type: TypeName,
    pub entity: EntityId,
    pub records: Vec<Record>,
}

impl<B: Backend> Store<B> {
    pub fn snapshot(&self, ty: EntityType) -> Result<Snapshot<'_, B>, Error> {
        let tip = self.tip(StoreRef::Entity(ty))?;
        self.snapshot_at(ty, tip)
    }

    pub fn snapshot_at(
        &self,
        ty: EntityType,
        tip: Option<B::Id>,
    ) -> Result<Snapshot<'_, B>, Error> {
        let root = tip
            .map(|id| self.backend.commit(id).map(|value| value.tree))
            .transpose()
            .map_err(Error::backend)?;
        let locations = match root {
            Some(root) => locations(&self.backend, ty, root)?,
            None => BTreeMap::new(),
        };
        Ok(Snapshot {
            backend: &self.backend,
            tip,
            root,
            locations,
        })
    }
}

impl<B: Backend> Snapshot<'_, B> {
    pub fn tip(&self) -> Option<B::Id> {
        self.tip
    }

    /// The log tree ids can be compared without reading the records.
    pub fn locations(&self) -> impl Iterator<Item = (&TypeName, EntityId, B::Id)> {
        self.locations
            .iter()
            .map(|((ty, id), &tree)| (ty, *id, tree))
    }

    pub fn log(&self, ty: &TypeName, entity: EntityId) -> Result<Option<StoredLog>, Error> {
        self.locations
            .get(&(ty.clone(), entity))
            .map(|&tree| stored_log::read(self.backend, ty, entity, tree))
            .transpose()
    }

    pub fn logs(&self) -> Result<Vec<StoredLog>, Error> {
        self.locations()
            .map(|(ty, id, tree)| stored_log::read(self.backend, ty, id, tree))
            .collect()
    }
}

fn locations<B: Backend>(
    backend: &B,
    expected: EntityType,
    root: B::Id,
) -> Result<Locations<B::Id>, Error> {
    let mut locations = BTreeMap::new();
    for ty in directories(backend, root)? {
        let name = type_directory(expected, &ty.name).map_err(|source| Error::Layout {
            tree: root.to_string(),
            source,
        })?;
        for c0 in directories(backend, ty.id)? {
            for c1 in directories(backend, c0.id)? {
                for leaf in directories(backend, c1.id)? {
                    let id = parse_entity_directory([&c0.name, &c1.name], &leaf.name).map_err(
                        |source| Error::Layout {
                            tree: c1.id.to_string(),
                            source,
                        },
                    )?;
                    locations.insert((name.clone(), id), leaf.id);
                }
            }
        }
    }
    Ok(locations)
}

pub(crate) fn directories<B: Backend>(
    backend: &B,
    tree: B::Id,
) -> Result<Vec<Entry<B::Id>>, Error> {
    let entries = backend.tree(tree).map_err(Error::backend)?;
    if entries.is_empty() {
        return Err(Error::EmptyTree(tree.to_string()));
    }
    for entry in &entries {
        if entry.mode != TREE_MODE {
            return Err(Error::TreeMode {
                tree: tree.to_string(),
                entry: String::from_utf8_lossy(&entry.name).into(),
                mode: entry.mode,
            });
        }
    }
    if entries.windows(2).any(|pair| pair[0].name >= pair[1].name) {
        return Err(Error::TreeOrder(tree.to_string()));
    }
    Ok(entries)
}
