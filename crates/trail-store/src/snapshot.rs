use std::{collections::BTreeMap, path::PathBuf};

use trail_backend_gix::{Entry, Git, Objects, TREE_MODE};
use trail_config::{Config, FILE_NAME};
use trail_id::EntityId;
use trail_layout::{entity_path, parse_entity_directory, type_directory};
use trail_object_id::ObjectId;
use trail_op::EntityType;

use crate::{Error, Store, StoredLog, shared, stored_log};

type Locations = BTreeMap<EntityType, BTreeMap<EntityId, ObjectId>>;

/// A pinned store tip whose configuration and root entries have been checked.
pub struct Head<'a> {
    pub(crate) backend: &'a Git,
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
    pub location: LogLocation<'a>,
}

pub enum Diff<'a> {
    UnavailableBase,
    Changes(Vec<LogDelta<'a>>),
}

pub enum LogDelta<'a> {
    Upsert(LogChange<'a>),
    Remove(EntityType, EntityId),
}

impl LogChange<'_> {
    pub fn entity(&self) -> EntityId {
        self.location.entity
    }
}

impl LogLocation<'_> {
    pub fn object_id(&self) -> ObjectId {
        self.tree
    }

    pub fn read(self) -> Result<StoredLog, Error> {
        stored_log::read(self.backend, self.entity, self.tree)
    }
}

pub(crate) fn staged_locations(
    backend: &Git,
    root: ObjectId,
    entities: impl IntoIterator<Item = (EntityType, EntityId)>,
) -> Result<Vec<LogLocation<'_>>, Error> {
    let root_entries = entries(&backend.objects(), root)?;
    let types = type_directories(root, &root_entries)?;
    entities
        .into_iter()
        .map(|(kind, id)| log_location(backend, &types, kind, id)?.ok_or(Error::TreePlan))
        .collect()
}

fn type_tree(types: &[TypeDirectory], ty: EntityType) -> Option<ObjectId> {
    types
        .iter()
        .find(|directory| directory.ty == ty)
        .map(|directory| directory.tree)
}

fn log_location<'a>(
    backend: &'a Git,
    types: &[TypeDirectory],
    ty: EntityType,
    entity: EntityId,
) -> Result<Option<LogLocation<'a>>, Error> {
    let Some(mut tree) = type_tree(types, ty) else {
        return Ok(None);
    };
    let path = entity_path(ty, entity);
    let [_, first, second, leaf] = path.components();
    let objects = backend.objects();
    for name in [first, second, leaf] {
        let Some(entry) = directories(&objects, tree)?
            .into_iter()
            .find(|entry| entry.name == name.as_bytes())
        else {
            return Ok(None);
        };
        tree = entry.id;
    }
    Ok(Some(LogLocation {
        backend,
        entity,
        tree,
    }))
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
        type_tree(&self.directories, ty)
    }

    pub(crate) fn snapshot_and_changes_from(
        &self,
        previous: &Self,
    ) -> Result<(Snapshot<'a>, Vec<ChangedLog>), Error> {
        let mut logs = scan_logs(
            &self.backend.objects(),
            |ty| previous.directory(ty),
            &self.directories,
            Scan::All,
        )?;
        let snapshot = self.with_locations(&logs);
        logs.retain(|log| log.old != Some(log.new));
        Ok((snapshot, logs))
    }

    pub fn log_location(
        &self,
        ty: EntityType,
        entity: EntityId,
    ) -> Result<Option<LogLocation<'a>>, Error> {
        log_location(self.backend, &self.directories, ty, entity)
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
        let Diff::Changes(changes) = self.diff_since(Some(base)).ok()? else {
            return None;
        };
        changes
            .into_iter()
            .map(|change| match change {
                LogDelta::Upsert(log) => Some(log),
                LogDelta::Remove(..) => None,
            })
            .collect()
    }

    /// Compares the pinned tree with a previously checked root, or an empty
    /// tree. Equal directories aren't read. A missing base can be rebuilt;
    /// an invalid tree at the pinned tip must be reported to the caller.
    pub fn diff_since(&self, old_root: Option<ObjectId>) -> Result<Diff<'a>, Error> {
        if old_root == Some(self.root) {
            return Ok(Diff::Changes(Vec::new()));
        }
        let objects = self.backend.objects();
        let old = if let Some(root) = old_root {
            let Ok(directories) =
                entries(&objects, root).and_then(|entries| type_directories(root, &entries))
            else {
                return Ok(Diff::UnavailableBase);
            };
            directories
        } else {
            Vec::new()
        };
        let mut types = EntityType::ALL;
        types.sort_unstable_by_key(|ty| ty.as_str());
        let pairs = types.into_iter().map(|ty| {
            let before = old.iter().find(|dir| dir.ty == ty).map(|dir| dir.tree);
            (
                ty,
                TreePair {
                    before,
                    after: self.directory(ty),
                },
            )
        });
        let entries = match scan_pairs(&objects, pairs, Scan::Delta) {
            Ok(entries) => entries,
            Err(ScanError::Base(_)) => return Ok(Diff::UnavailableBase),
            Err(ScanError::Target(error)) => return Err(error),
        };
        Ok(Diff::Changes(
            entries
                .into_iter()
                .map(|(ty, entity, pair)| match pair.after {
                    Some(tree) => LogDelta::Upsert(LogChange {
                        ty,
                        location: LogLocation {
                            backend: self.backend,
                            entity,
                            tree,
                        },
                    }),
                    None => LogDelta::Remove(ty, entity),
                })
                .collect(),
        ))
    }

    pub fn snapshot(&self) -> Result<Snapshot<'a>, Error> {
        self.snapshot_directories(self.directories.iter())
    }

    /// Scans only the projects and identities at this tip.
    pub fn project_snapshot(&self) -> Result<Snapshot<'a>, Error> {
        self.snapshot_directories(
            self.directories
                .iter()
                .filter(|dir| dir.ty != EntityType::Task),
        )
    }

    fn snapshot_directories<'head>(
        &self,
        directories: impl Iterator<Item = &'head TypeDirectory>,
    ) -> Result<Snapshot<'a>, Error> {
        let logs = scan_logs(&self.backend.objects(), |_| None, directories, Scan::All)?;
        Ok(self.with_locations(&logs))
    }

    fn with_locations(&self, logs: &[ChangedLog]) -> Snapshot<'a> {
        let mut locations = Locations::new();
        for log in logs {
            locations
                .entry(log.ty)
                .or_default()
                .insert(log.entity, log.new);
        }
        Snapshot {
            backend: self.backend,
            tip: self.tip,
            locations,
        }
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

    pub fn is_empty(&self) -> bool {
        self.locations().next().is_none()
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
        self.locations_of(ty)
            .map(|(id, tree)| stored_log::read(self.backend, id, tree))
            .collect()
    }

    pub(crate) fn locations_of(
        &self,
        ty: EntityType,
    ) -> impl Iterator<Item = (EntityId, ObjectId)> + '_ {
        self.locations
            .get(&ty)
            .into_iter()
            .flatten()
            .map(|(&id, &tree)| (id, tree))
    }
}

pub(crate) struct ChangedLog {
    pub ty: EntityType,
    pub entity: EntityId,
    pub old: Option<ObjectId>,
    pub new: ObjectId,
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

#[derive(Clone, Copy)]
enum Scan {
    All,
    Delta,
}

#[derive(Clone, Copy)]
struct TreePair {
    before: Option<ObjectId>,
    after: Option<ObjectId>,
}

#[derive(Debug)]
enum ScanError {
    Base(Error),
    Target(Error),
}

impl ScanError {
    fn into_source(self) -> Error {
        match self {
            Self::Base(error) | Self::Target(error) => error,
        }
    }
}

fn scan_logs<'head>(
    objects: &Objects<'_>,
    previous: impl Fn(EntityType) -> Option<ObjectId>,
    directories: impl IntoIterator<Item = &'head TypeDirectory>,
    scan: Scan,
) -> Result<Vec<ChangedLog>, Error> {
    let pairs = directories.into_iter().map(|&TypeDirectory { ty, tree }| {
        (
            ty,
            TreePair {
                before: previous(ty),
                after: Some(tree),
            },
        )
    });
    Ok(scan_pairs(objects, pairs, scan)
        .map_err(ScanError::into_source)?
        .into_iter()
        .filter_map(|(ty, entity, pair)| {
            Some(ChangedLog {
                ty,
                entity,
                old: pair.before,
                new: pair.after?,
            })
        })
        .collect())
}

fn scan_pairs(
    objects: &Objects<'_>,
    pairs: impl IntoIterator<Item = (EntityType, TreePair)>,
    scan: Scan,
) -> Result<Vec<(EntityType, EntityId, TreePair)>, ScanError> {
    let mut logs = Vec::new();
    for (ty, pair) in pairs {
        for first in scan_directories(objects, pair, scan)? {
            for second in scan_directories(objects, first.roots, scan)? {
                for leaf in scan_directories(objects, second.roots, scan)? {
                    let entity = parse_entity_directory([&first.name, &second.name], &leaf.name)
                        .map_err(|source| {
                            let error = Error::Layout {
                                tree: leaf.parent,
                                source,
                            };
                            if leaf.roots.after.is_some() {
                                ScanError::Target(error)
                            } else {
                                ScanError::Base(error)
                            }
                        })?;
                    logs.push((ty, entity, leaf.roots));
                }
            }
        }
    }
    Ok(logs)
}

struct Child {
    name: Vec<u8>,
    parent: ObjectId,
    roots: TreePair,
}

pub(crate) fn named<'a>(entries: &'a [Entry], name: &[u8]) -> Option<&'a Entry> {
    entries
        .binary_search_by(|entry| entry.name.as_slice().cmp(name))
        .ok()
        .and_then(|index| entries.get(index))
}

fn scan_directories(
    objects: &Objects<'_>,
    pair: TreePair,
    scan: Scan,
) -> Result<Vec<Child>, ScanError> {
    if pair.before == pair.after && !matches!(scan, Scan::All) {
        return Ok(Vec::new());
    }
    let target = pair
        .after
        .map(|tree| directories(objects, tree).map(|entries| (tree, entries)))
        .transpose()
        .map_err(ScanError::Target)?;
    let before = if pair.before == pair.after {
        None
    } else {
        pair.before
            .map(|tree| directories(objects, tree).map(|entries| (tree, entries)))
            .transpose()
            .map_err(ScanError::Base)?
    };
    let mut children = Vec::new();
    if let (Scan::Delta, Some((parent, entries))) = (scan, &before) {
        for entry in entries {
            if target
                .as_ref()
                .is_none_or(|(_, new)| named(new, &entry.name).is_none())
            {
                children.push(Child {
                    name: entry.name.clone(),
                    parent: *parent,
                    roots: TreePair {
                        before: Some(entry.id),
                        after: None,
                    },
                });
            }
        }
    }
    if let Some((parent, entries)) = target {
        for entry in entries {
            let earlier = if pair.before == pair.after {
                Some(entry.id)
            } else {
                before
                    .as_ref()
                    .and_then(|(_, old)| named(old, &entry.name))
                    .map(|entry| entry.id)
            };
            if matches!(scan, Scan::All) || earlier != Some(entry.id) {
                children.push(Child {
                    name: entry.name,
                    parent,
                    roots: TreePair {
                        before: earlier,
                        after: Some(entry.id),
                    },
                });
            }
        }
    }
    Ok(children)
}

pub(crate) fn require_directory(tree: ObjectId, entry: &Entry) -> Result<(), Error> {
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

pub(crate) fn entries(objects: &Objects<'_>, tree: ObjectId) -> Result<Vec<Entry>, Error> {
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
