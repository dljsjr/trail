use std::collections::BTreeMap;

use trail_backend_gix::{Entry, Git, TREE_MODE};
use trail_config::FILE_NAME;
use trail_id::EntityId;
use trail_layout::{parse_entity_directory, type_directory};
use trail_object_id::ObjectId;
use trail_op::{EntityType, Record};

use crate::{Error, Store, shared, stored_log};

type Locations = BTreeMap<EntityType, BTreeMap<EntityId, ObjectId>>;

pub struct Snapshot<'a> {
    pub(crate) backend: &'a Git,
    pub(crate) tip: ObjectId,
    pub(crate) root: ObjectId,
    locations: Locations,
}

#[derive(Debug, PartialEq, Eq)]
pub struct StoredLog {
    pub entity: EntityId,
    pub records: Vec<Record>,
}

impl Store {
    pub fn snapshot(&self) -> Result<Snapshot<'_>, Error> {
        self.snapshot_at(self.tip()?)
    }

    pub fn snapshot_at(&self, tip: ObjectId) -> Result<Snapshot<'_>, Error> {
        Snapshot::read(&self.backend, tip)
    }
}

impl<'a> Snapshot<'a> {
    pub(crate) fn read(backend: &'a Git, tip: ObjectId) -> Result<Self, Error> {
        let root = backend.commit(tip)?.tree;
        let entries = entries(backend, root)?;
        shared::read_config(backend, tip, &entries)?;
        let mut locations = Locations::new();
        for log in changed_types(backend, None, root, entries)? {
            locations
                .entry(log.ty)
                .or_default()
                .insert(log.entity, log.new);
        }
        Ok(Self {
            backend,
            tip,
            root,
            locations,
        })
    }

    pub fn tip(&self) -> ObjectId {
        self.tip
    }

    pub(crate) fn location(&self, ty: EntityType, entity: EntityId) -> Option<ObjectId> {
        self.locations.get(&ty)?.get(&entity).copied()
    }

    pub fn contains(&self, ty: EntityType, entity: EntityId) -> bool {
        self.location(ty, entity).is_some()
    }

    pub(crate) fn contains_all_from(&self, other: &Self) -> bool {
        other
            .locations
            .iter()
            .all(|(&kind, locations)| locations.keys().all(|&entity| self.contains(kind, entity)))
    }

    pub fn log(&self, ty: EntityType, entity: EntityId) -> Result<Option<StoredLog>, Error> {
        self.location(ty, entity)
            .map(|tree| stored_log::read(self.backend, entity, tree))
            .transpose()
    }

    pub fn logs(&self, ty: EntityType) -> Result<Vec<StoredLog>, Error> {
        self.locations
            .get(&ty)
            .into_iter()
            .flatten()
            .map(|(&id, &tree)| stored_log::read(self.backend, id, tree))
            .collect()
    }
}

pub(crate) struct ChangedLog {
    pub ty: EntityType,
    pub entity: EntityId,
    pub old: Option<ObjectId>,
    pub new: ObjectId,
}

pub(crate) fn changed_logs(
    backend: &Git,
    old: Option<ObjectId>,
    new: ObjectId,
) -> Result<Vec<ChangedLog>, Error> {
    if old == Some(new) {
        return Ok(Vec::new());
    }
    changed_types(backend, old, new, entries(backend, new)?)
}

fn changed_types(
    backend: &Git,
    old: Option<ObjectId>,
    new: ObjectId,
    entries: Vec<Entry>,
) -> Result<Vec<ChangedLog>, Error> {
    let before = old
        .map(|root| self::entries(backend, root))
        .transpose()?
        .unwrap_or_default();
    let mut logs = Vec::new();
    for root_entry in entries.into_iter().filter(|entry| entry.name != FILE_NAME) {
        require_directory(new, &root_entry)?;
        let ty = type_directory(&root_entry.name).map_err(|source| match source {
            trail_layout::Error::NewerDirectory(newer) => newer.into(),
            source => Error::Layout { tree: new, source },
        })?;
        let Some(ty_dir) = difference(&before, root_entry) else {
            continue;
        };
        for c0 in changed_directories(backend, ty_dir.old, ty_dir.new)? {
            for c1 in changed_directories(backend, c0.old, c0.new)? {
                for leaf in changed_directories(backend, c1.old, c1.new)? {
                    let entity = parse_entity_directory([&c0.name, &c1.name], &leaf.name).map_err(
                        |source| Error::Layout {
                            tree: c1.new,
                            source,
                        },
                    )?;
                    logs.push(ChangedLog {
                        ty,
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

struct ChangedDirectory {
    name: Vec<u8>,
    old: Option<ObjectId>,
    new: ObjectId,
}

fn difference(before: &[Entry], entry: Entry) -> Option<ChangedDirectory> {
    let old = before
        .binary_search_by(|other| other.name.cmp(&entry.name))
        .ok()
        .and_then(|position| before.get(position))
        .map(|entry| entry.id);
    (old != Some(entry.id)).then_some(ChangedDirectory {
        name: entry.name,
        old,
        new: entry.id,
    })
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
        .filter_map(|entry| difference(&before, entry))
        .collect())
}

fn require_directory(tree: ObjectId, entry: &Entry) -> Result<(), Error> {
    if entry.mode == TREE_MODE {
        Ok(())
    } else {
        Err(Error::TreeMode {
            tree,
            entry: String::from_utf8_lossy(&entry.name).into(),
            mode: entry.mode,
        })
    }
}

fn entries(backend: &Git, tree: ObjectId) -> Result<Vec<Entry>, Error> {
    let entries = backend.tree(tree)?;
    if entries.is_empty() {
        return Err(Error::EmptyTree(tree));
    }
    if entries.windows(2).any(|pair| pair[0].name >= pair[1].name) {
        return Err(Error::TreeOrder(tree));
    }
    Ok(entries)
}

pub(crate) fn directories(backend: &Git, tree: ObjectId) -> Result<Vec<Entry>, Error> {
    let entries = entries(backend, tree)?;
    for entry in &entries {
        require_directory(tree, entry)?;
    }
    Ok(entries)
}
