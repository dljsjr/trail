use std::{collections::BTreeMap, path::PathBuf};

use trail_backend_gix::{Entry, Git, Objects, TREE_MODE};
use trail_config::{Config, FILE_NAME};
use trail_id::EntityId;
use trail_layout::{entity_path, parse_entity_directory, type_directory};
use trail_object_id::ObjectId;
use trail_op::{EntityType, OrderedRecords};

use crate::{Error, Store, shared, stored_log};

type Locations = BTreeMap<EntityType, BTreeMap<EntityId, ObjectId>>;

/// A pinned store tip whose configuration and root entries have been checked.
pub struct Head<'a> {
    backend: &'a Git,
    tip: ObjectId,
    root: ObjectId,
    config: shared::ConfigBlob,
    directories: Vec<TypeDirectory>,
}

struct TypeDirectory {
    ty: EntityType,
    tree: ObjectId,
}

pub struct Snapshot<'a> {
    pub(crate) backend: &'a Git,
    pub(crate) tip: ObjectId,
    pub(crate) root: ObjectId,
    locations: Locations,
}

/// The log at a checked path in a pinned snapshot of the ref.
pub struct LogLocation<'a> {
    backend: &'a Git,
    entity: EntityId,
    tree: ObjectId,
}

pub struct LogChange<'a> {
    pub ty: EntityType,
    pub entity: EntityId,
    pub location: LogLocation<'a>,
}

impl LogLocation<'_> {
    pub fn object_id(&self) -> ObjectId {
        self.tree
    }

    pub fn read(self) -> Result<StoredLog, Error> {
        stored_log::read(self.backend, self.entity, self.tree)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct StoredLog {
    pub entity: EntityId,
    pub records: OrderedRecords,
}

impl Store {
    pub fn snapshot(&self) -> Result<Snapshot<'_>, Error> {
        self.head()?.snapshot()
    }

    pub fn snapshot_at(&self, tip: ObjectId) -> Result<Snapshot<'_>, Error> {
        Head::read(&self.backend, tip)?.snapshot()
    }

    pub fn head(&self) -> Result<Head<'_>, Error> {
        Head::read(&self.backend, self.tip()?)
    }
}

impl<'a> Head<'a> {
    pub(crate) fn read(backend: &'a Git, tip: ObjectId) -> Result<Self, Error> {
        let root = backend.commit(tip)?.tree;
        let entries = entries(&backend.objects(), root)?;
        let config = shared::read_config(backend, tip, &entries)?;
        let directories = type_directories(root, &entries)?;
        Ok(Self {
            backend,
            tip,
            root,
            config,
            directories,
        })
    }

    pub fn tip(&self) -> ObjectId {
        self.tip
    }

    pub fn tree(&self) -> ObjectId {
        self.root
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.backend.state_dir().join("cache")
    }

    pub(crate) fn config(&self) -> Config {
        self.config.value
    }

    fn directory(&self, ty: EntityType) -> Option<ObjectId> {
        self.directories
            .iter()
            .find(|directory| directory.ty == ty)
            .map(|directory| directory.tree)
    }

    pub(crate) fn changed_from(&self, previous: &Self) -> Result<Vec<ChangedLog>, Error> {
        changed_types(
            &self.backend.objects(),
            |ty| previous.directory(ty),
            &self.directories,
            |_, _| {},
        )
    }

    pub fn log_location(
        &self,
        ty: EntityType,
        entity: EntityId,
    ) -> Result<Option<LogLocation<'a>>, Error> {
        let Some(mut tree) = self.directory(ty) else {
            return Ok(None);
        };
        for name in entity_path(ty, entity).into_iter().skip(1) {
            let Some(entry) = directories(&self.backend.objects(), tree)?
                .into_iter()
                .find(|entry| entry.name == name.as_bytes())
            else {
                return Ok(None);
            };
            tree = entry.id;
        }
        Ok(Some(LogLocation {
            backend: self.backend,
            entity,
            tree,
        }))
    }

    /// Lists logs needing validation only when the change cannot invalidate a
    /// reference in an unchanged log. The base tree must have been validated.
    /// `None` includes walk errors; use the full snapshot for the diagnostic.
    pub fn changed_since(&self, base: ObjectId) -> Option<Vec<LogChange<'a>>> {
        let objects = self.backend.objects();
        let before = entries(&objects, base).ok()?;
        if !before.iter().all(|entry| {
            if entry.name == FILE_NAME {
                entry.id == self.config.id
            } else {
                self.directories
                    .iter()
                    .any(|directory| directory.ty.as_str().as_bytes() == entry.name)
            }
        }) {
            return None;
        }
        let mut additions_and_changes_only = true;
        let logs = changed_types(
            &objects,
            |ty| named(&before, ty.as_str().as_bytes()).map(|entry| entry.id),
            &self.directories,
            |before, after| {
                additions_and_changes_only &= keeps_entries(before, after);
            },
        )
        .ok()?;
        additions_and_changes_only.then(|| {
            logs.into_iter()
                .map(|log| LogChange {
                    ty: log.ty,
                    entity: log.entity,
                    location: LogLocation {
                        backend: self.backend,
                        entity: log.entity,
                        tree: log.new,
                    },
                })
                .collect()
        })
    }

    pub fn snapshot(&self) -> Result<Snapshot<'a>, Error> {
        let mut locations = Locations::new();
        for log in changed_types(
            &self.backend.objects(),
            |_| None,
            &self.directories,
            |_, _| {},
        )? {
            locations
                .entry(log.ty)
                .or_default()
                .insert(log.entity, log.new);
        }
        Ok(Snapshot {
            backend: self.backend,
            tip: self.tip,
            root: self.root,
            locations,
        })
    }
}

impl<'a> Snapshot<'a> {
    pub fn tip(&self) -> ObjectId {
        self.tip
    }

    pub fn log_id(&self, ty: EntityType, entity: EntityId) -> Option<ObjectId> {
        self.locations.get(&ty)?.get(&entity).copied()
    }

    pub fn contains(&self, ty: EntityType, entity: EntityId) -> bool {
        self.log_id(ty, entity).is_some()
    }

    pub(crate) fn contains_all_from(&self, other: &Self) -> bool {
        other
            .locations
            .iter()
            .all(|(&kind, locations)| locations.keys().all(|&entity| self.contains(kind, entity)))
    }

    /// Log paths in the same order as the Git tree.
    pub(crate) fn locations(&self) -> impl Iterator<Item = (EntityType, EntityId, ObjectId)> + '_ {
        let mut types = EntityType::ALL;
        types.sort_unstable_by_key(|ty| ty.as_str());
        types.into_iter().flat_map(|ty| {
            self.locations
                .get(&ty)
                .into_iter()
                .flatten()
                .map(move |(&id, &tree)| (ty, id, tree))
        })
    }

    pub fn log(&self, ty: EntityType, entity: EntityId) -> Result<Option<StoredLog>, Error> {
        self.log_id(ty, entity)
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
    objects: &Objects<'_>,
    old: Option<ObjectId>,
    new: ObjectId,
) -> Result<Vec<ChangedLog>, Error> {
    if old == Some(new) {
        return Ok(Vec::new());
    }
    let after = type_directories(new, &entries(objects, new)?)?;
    let before = old
        .map(|tree| entries(objects, tree))
        .transpose()?
        .unwrap_or_default();
    changed_types(
        objects,
        |ty| named(&before, ty.as_str().as_bytes()).map(|entry| entry.id),
        &after,
        |_, _| {},
    )
}

fn type_directories(tree: ObjectId, entries: &[Entry]) -> Result<Vec<TypeDirectory>, Error> {
    entries
        .iter()
        .filter(|entry| entry.name != FILE_NAME)
        .map(|entry| {
            Ok(TypeDirectory {
                ty: entry_type(tree, entry)?,
                tree: entry.id,
            })
        })
        .collect()
}

fn entry_type(tree: ObjectId, entry: &Entry) -> Result<EntityType, Error> {
    require_directory(tree, entry)?;
    type_directory(&entry.name).map_err(|source| match source {
        trail_layout::Error::NewerDirectory(newer) => newer.into(),
        source => Error::Layout { tree, source },
    })
}

fn changed_types(
    objects: &Objects<'_>,
    previous: impl Fn(EntityType) -> Option<ObjectId>,
    directories: &[TypeDirectory],
    mut compare: impl FnMut(&[Entry], &[Entry]),
) -> Result<Vec<ChangedLog>, Error> {
    let mut logs = Vec::new();
    for &TypeDirectory { ty, tree } in directories {
        let old = previous(ty);
        if old == Some(tree) {
            continue;
        }
        for c0 in changed_directories(objects, old, tree, &mut compare)? {
            for c1 in changed_directories(objects, c0.old, c0.new, &mut compare)? {
                for leaf in changed_directories(objects, c1.old, c1.new, &mut compare)? {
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

fn named<'a>(entries: &'a [Entry], name: &[u8]) -> Option<&'a Entry> {
    entries
        .binary_search_by(|entry| entry.name.as_slice().cmp(name))
        .ok()
        .and_then(|index| entries.get(index))
}

fn keeps_entries(before: &[Entry], after: &[Entry]) -> bool {
    before
        .iter()
        .all(|entry| named(after, &entry.name).is_some())
}

fn difference(before: &[Entry], entry: &Entry) -> Option<ChangedDirectory> {
    let old = named(before, &entry.name).map(|entry| entry.id);
    (old != Some(entry.id)).then(|| ChangedDirectory {
        name: entry.name.clone(),
        old,
        new: entry.id,
    })
}

fn changed_directories(
    objects: &Objects<'_>,
    old: Option<ObjectId>,
    new: ObjectId,
    compare: &mut impl FnMut(&[Entry], &[Entry]),
) -> Result<Vec<ChangedDirectory>, Error> {
    let before = old
        .map(|tree| directories(objects, tree))
        .transpose()?
        .unwrap_or_default();
    let after = directories(objects, new)?;
    compare(&before, &after);
    Ok(after
        .iter()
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

fn entries(objects: &Objects<'_>, tree: ObjectId) -> Result<Vec<Entry>, Error> {
    let entries = objects.tree(tree)?;
    if entries.is_empty() {
        return Err(Error::EmptyTree(tree));
    }
    if entries.windows(2).any(|pair| pair[0].name >= pair[1].name) {
        return Err(Error::TreeOrder(tree));
    }
    Ok(entries)
}

fn directories(objects: &Objects<'_>, tree: ObjectId) -> Result<Vec<Entry>, Error> {
    let entries = entries(objects, tree)?;
    for entry in &entries {
        require_directory(tree, entry)?;
    }
    Ok(entries)
}
