use std::collections::{BTreeMap, BTreeSet};

use trail_backend::{BLOB_MODE, Backend, TREE_MODE};
use trail_id::{EntityId, OpId};
use trail_name_grammar::TypeName;
use trail_op::Record;
use trail_prolly::{ChunkName, Entry, Log, Tail};

use crate::{Error, StoredLog, snapshot::ChangedLog};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Chunk,
    Index,
}

pub(crate) struct Child<I> {
    pub name: ChunkName,
    pub id: I,
    pub kind: Kind,
}

pub(crate) struct Reusable<I>(BTreeMap<ChunkName, Vec<Child<I>>>);

impl<I: Copy + Ord> Reusable<I> {
    pub(crate) fn from_logs<B: Backend<Id = I>>(backend: &B, roots: [I; 2]) -> Result<Self, Error> {
        let mut objects = BTreeMap::<_, Vec<_>>::new();
        let mut pending = Vec::from(roots);
        let mut seen = BTreeSet::new();
        while let Some(tree) = pending.pop() {
            if !seen.insert(tree) {
                continue;
            }
            for child in read_node(backend, tree)? {
                if child.kind == Kind::Index {
                    pending.push(child.id);
                }
                objects.entry(child.name.clone()).or_default().push(child);
            }
        }
        Ok(Self(objects))
    }

    pub(crate) fn find<B: Backend<Id = I>>(
        &self,
        backend: &B,
        entry: &Entry,
    ) -> Result<Option<I>, Error> {
        for child in self.0.get(entry.name()).into_iter().flatten() {
            let matches = match (entry, child.kind) {
                (Entry::Chunk { bytes, .. }, Kind::Chunk) => {
                    backend.blob(child.id).map_err(Error::backend)? == *bytes
                }
                (Entry::Index { entries, .. }, Kind::Index) => {
                    read_entries(backend, child.id)? == *entries
                }
                _ => false,
            };
            if matches {
                return Ok(Some(child.id));
            }
        }
        Ok(None)
    }
}

pub(crate) fn read<B: Backend>(
    backend: &B,
    ty: &TypeName,
    entity: EntityId,
    tree: B::Id,
) -> Result<StoredLog, Error> {
    let read = || -> Result<_, Error> {
        let entries = read_entries(backend, tree)?;
        let log = Log::read(&entries)?;
        for record in log.records() {
            if record.entity() != entity || record.entity_type() != ty.as_str() {
                return Err(Error::WrongRecord(record.id()));
            }
        }
        Ok(StoredLog {
            entity_type: ty.clone(),
            entity,
            records: log.records().to_vec(),
        })
    };
    read().map_err(|source| Error::InvalidLog {
        entity,
        tree: tree.to_string(),
        source: Box::new(source),
    })
}

/// The records of a changed log that its old tree doesn't hold.
pub(crate) fn added<B: Backend>(
    backend: &B,
    log: &ChangedLog<B::Id>,
) -> Result<Vec<Record>, Error> {
    let read = || -> Result<_, Error> {
        let Differing { fresh, stale } = differing_chunks(backend, log.old, log.new)?;
        let held: BTreeSet<OpId> = records(backend, &stale)?.iter().map(Record::id).collect();
        let mut added = records(backend, &fresh)?;
        added.retain(|record| !held.contains(&record.id()));
        for record in &added {
            if record.entity() != log.entity || record.entity_type() != log.entity_type.as_str() {
                return Err(Error::WrongRecord(record.id()));
            }
        }
        Ok(added)
    };
    read().map_err(|source| Error::InvalidLog {
        entity: log.entity,
        tree: log.new.to_string(),
        source: Box::new(source),
    })
}

/// The history parts that only one of two log trees holds.
struct Differing<I> {
    fresh: Vec<Child<I>>,
    stale: Vec<Child<I>>,
}

/// A subtree that both logs hold is not read, at whatever level it is.
fn differing_chunks<B: Backend>(
    backend: &B,
    old: Option<B::Id>,
    new: B::Id,
) -> Result<Differing<B::Id>, Error> {
    let new_height = height(backend, new)?;
    let old_height = old.map(|tree| height(backend, tree)).transpose()?;
    let (mut fresh, mut stale) = (Vec::new(), Vec::new());
    for level in (1..=new_height.max(old_height.unwrap_or(0))).rev() {
        if level == new_height {
            fresh.push(new);
        }
        if old_height == Some(level) {
            stale.extend(old);
        }
        drop_shared(&mut fresh, &mut stale, |&tree| tree);
        if level > 1 {
            fresh = ids(children(backend, &fresh)?);
            stale = ids(children(backend, &stale)?);
        }
    }
    let (mut fresh, mut stale) = (children(backend, &fresh)?, children(backend, &stale)?);
    drop_shared(&mut fresh, &mut stale, |child| child.id);
    Ok(Differing { fresh, stale })
}

/// The number of tree levels of a log, down to its history parts.
fn height<B: Backend>(backend: &B, tree: B::Id) -> Result<usize, Error> {
    let first = read_node(backend, tree)?
        .into_iter()
        .next()
        .ok_or_else(|| Error::EmptyTree(tree.to_string()))?;
    Ok(match first.kind {
        Kind::Chunk => 1,
        Kind::Index => 1 + height(backend, first.id)?,
    })
}

fn children<B: Backend>(backend: &B, trees: &[B::Id]) -> Result<Vec<Child<B::Id>>, Error> {
    let mut children = Vec::new();
    for &tree in trees {
        children.extend(read_node(backend, tree)?);
    }
    Ok(children)
}

fn ids<I>(children: Vec<Child<I>>) -> Vec<I> {
    children.into_iter().map(|child| child.id).collect()
}

fn drop_shared<T, I: Copy + Ord>(left: &mut Vec<T>, right: &mut Vec<T>, id: impl Fn(&T) -> I) {
    let in_left: BTreeSet<I> = left.iter().map(&id).collect();
    let in_right: BTreeSet<I> = right.iter().map(&id).collect();
    left.retain(|item| !in_right.contains(&id(item)));
    right.retain(|item| !in_left.contains(&id(item)));
}

fn records<B: Backend>(backend: &B, chunks: &[Child<B::Id>]) -> Result<Vec<Record>, Error> {
    let mut records = Vec::new();
    for chunk in chunks {
        let bytes = backend.blob(chunk.id).map_err(Error::backend)?;
        records.extend(trail_prolly::read_chunk(&chunk.name, &bytes)?);
    }
    Ok(records)
}

fn read_entries<B: Backend>(backend: &B, tree: B::Id) -> Result<Vec<Entry>, Error> {
    read_node(backend, tree)?
        .into_iter()
        .map(|child| match child.kind {
            Kind::Chunk => Ok(Entry::Chunk {
                name: child.name,
                bytes: backend.blob(child.id).map_err(Error::backend)?,
            }),
            Kind::Index => Ok(Entry::Index {
                name: child.name,
                entries: read_entries(backend, child.id)?,
            }),
        })
        .collect()
}

pub(crate) fn tail<B: Backend>(backend: &B, entity: EntityId, root: B::Id) -> Result<Tail, Error> {
    let read = || -> Result<_, Error> {
        let mut spine = Vec::new();
        let mut at = root;
        loop {
            let children = read_node(backend, at)?;
            let last = children
                .last()
                .ok_or_else(|| Error::EmptyTree(at.to_string()))?;
            let (id, kind) = (last.id, last.kind);
            if children.iter().any(|child| child.kind != kind) {
                return Err(Error::MixedNode(at.to_string()));
            }
            spine.push(children.into_iter().map(|child| child.name).collect());
            if kind == Kind::Chunk {
                let bytes = backend.blob(id).map_err(Error::backend)?;
                return Ok(Tail::read(spine, bytes)?);
            }
            at = id;
        }
    };
    read().map_err(|source| Error::InvalidLog {
        entity,
        tree: root.to_string(),
        source: Box::new(source),
    })
}

fn read_node<B: Backend>(backend: &B, tree: B::Id) -> Result<Vec<Child<B::Id>>, Error> {
    backend
        .tree(tree)
        .map_err(Error::backend)?
        .into_iter()
        .map(|entry| {
            let name = String::from_utf8_lossy(&entry.name);
            let kind = match entry.mode {
                BLOB_MODE => Kind::Chunk,
                TREE_MODE => Kind::Index,
                mode => {
                    return Err(Error::TreeMode {
                        tree: tree.to_string(),
                        entry: name.into(),
                        mode,
                    });
                }
            };
            let parsed = name.parse().map_err(|source| Error::ChunkName {
                tree: tree.to_string(),
                name: name.into_owned(),
                source,
            })?;
            Ok(Child {
                name: parsed,
                id: entry.id,
                kind,
            })
        })
        .collect()
}
