use std::collections::{BTreeMap, BTreeSet};

use trail_backend_gix::{BLOB_MODE, Git, TREE_MODE};
use trail_id::{EntityId, OpId};
use trail_name_grammar::TypeName;
use trail_object_id::ObjectId;
use trail_op::Record;
use trail_prolly::{ChunkName, Entry, Log, Tail};

use crate::{Error, StoredLog, snapshot::ChangedLog};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Chunk,
    Index,
}

pub(crate) struct Child {
    pub name: ChunkName,
    pub id: ObjectId,
    pub kind: Kind,
}

/// The objects that the logs read through it hold, so that a log written from
/// the same records can name them instead of writing them again.
#[derive(Default)]
pub(crate) struct Reusable(BTreeMap<ChunkName, Vec<(ObjectId, Entry)>>);

impl Reusable {
    pub(crate) fn read(
        &mut self,
        backend: &Git,
        ty: &TypeName,
        entity: EntityId,
        tree: ObjectId,
    ) -> Result<StoredLog, Error> {
        read_seeing(backend, ty, entity, tree, &mut |id, entry| {
            self.0
                .entry(entry.name().clone())
                .or_default()
                .push((id, entry.clone()));
        })
    }

    pub(crate) fn find(&self, entry: &Entry) -> Option<ObjectId> {
        self.0
            .get(entry.name())?
            .iter()
            .find_map(|(id, read)| (read == entry).then_some(*id))
    }
}

pub(crate) fn read(
    backend: &Git,
    ty: &TypeName,
    entity: EntityId,
    tree: ObjectId,
) -> Result<StoredLog, Error> {
    read_seeing(backend, ty, entity, tree, &mut |_, _| {})
}

/// Reads a log, and shows `seen` each object that holds a part of it.
fn read_seeing(
    backend: &Git,
    ty: &TypeName,
    entity: EntityId,
    tree: ObjectId,
    seen: &mut dyn FnMut(ObjectId, &Entry),
) -> Result<StoredLog, Error> {
    let mut read = || -> Result<_, Error> {
        let entries = read_entries(backend, tree, seen)?;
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
        tree,
        source: Box::new(source),
    })
}

/// The records of a changed log that its old tree doesn't hold.
pub(crate) fn added(backend: &Git, log: &ChangedLog) -> Result<Vec<Record>, Error> {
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
        tree: log.new,
        source: Box::new(source),
    })
}

/// The history parts that only one of two log trees holds.
struct Differing {
    fresh: Vec<Child>,
    stale: Vec<Child>,
}

/// A subtree that both logs hold is not read, at whatever level it is.
fn differing_chunks(
    backend: &Git,
    old: Option<ObjectId>,
    new: ObjectId,
) -> Result<Differing, Error> {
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
fn height(backend: &Git, tree: ObjectId) -> Result<usize, Error> {
    let first = read_node(backend, tree)?
        .into_iter()
        .next()
        .ok_or_else(|| Error::EmptyTree(tree))?;
    Ok(match first.kind {
        Kind::Chunk => 1,
        Kind::Index => 1 + height(backend, first.id)?,
    })
}

fn children(backend: &Git, trees: &[ObjectId]) -> Result<Vec<Child>, Error> {
    let mut children = Vec::new();
    for &tree in trees {
        children.extend(read_node(backend, tree)?);
    }
    Ok(children)
}

fn ids(children: Vec<Child>) -> Vec<ObjectId> {
    children.into_iter().map(|child| child.id).collect()
}

fn drop_shared<T>(left: &mut Vec<T>, right: &mut Vec<T>, id: impl Fn(&T) -> ObjectId) {
    let in_left: BTreeSet<ObjectId> = left.iter().map(&id).collect();
    let in_right: BTreeSet<ObjectId> = right.iter().map(&id).collect();
    left.retain(|item| !in_right.contains(&id(item)));
    right.retain(|item| !in_left.contains(&id(item)));
}

fn records(backend: &Git, chunks: &[Child]) -> Result<Vec<Record>, Error> {
    let mut records = Vec::new();
    for chunk in chunks {
        let bytes = backend.blob(chunk.id)?;
        records.extend(trail_prolly::read_chunk(&chunk.name, &bytes)?);
    }
    Ok(records)
}

fn read_entries(
    backend: &Git,
    tree: ObjectId,
    seen: &mut dyn FnMut(ObjectId, &Entry),
) -> Result<Vec<Entry>, Error> {
    read_node(backend, tree)?
        .into_iter()
        .map(|child| {
            let entry = match child.kind {
                Kind::Chunk => Entry::Chunk {
                    name: child.name,
                    bytes: backend.blob(child.id)?,
                },
                Kind::Index => Entry::Index {
                    name: child.name,
                    entries: read_entries(backend, child.id, seen)?,
                },
            };
            seen(child.id, &entry);
            Ok(entry)
        })
        .collect()
}

pub(crate) fn tail(backend: &Git, entity: EntityId, root: ObjectId) -> Result<Tail, Error> {
    let read = || -> Result<_, Error> {
        let mut spine = Vec::new();
        let mut at = root;
        loop {
            let children = read_node(backend, at)?;
            let last = children.last().ok_or_else(|| Error::EmptyTree(at))?;
            let (id, kind) = (last.id, last.kind);
            if children.iter().any(|child| child.kind != kind) {
                return Err(Error::MixedNode(at));
            }
            spine.push(children.into_iter().map(|child| child.name).collect());
            if kind == Kind::Chunk {
                let bytes = backend.blob(id)?;
                return Ok(Tail::read(spine, bytes)?);
            }
            at = id;
        }
    };
    read().map_err(|source| Error::InvalidLog {
        entity,
        tree: root,
        source: Box::new(source),
    })
}

fn read_node(backend: &Git, tree: ObjectId) -> Result<Vec<Child>, Error> {
    backend
        .tree(tree)?
        .into_iter()
        .map(|entry| {
            let name = String::from_utf8_lossy(&entry.name);
            let kind = match entry.mode {
                BLOB_MODE => Kind::Chunk,
                TREE_MODE => Kind::Index,
                mode => {
                    return Err(Error::TreeMode {
                        tree,
                        entry: name.into(),
                        mode,
                    });
                }
            };
            let parsed = name.parse().map_err(|source| Error::ChunkName {
                tree,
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

#[cfg(test)]
mod tests {
    use trail_testkit::GixFixture;

    use super::*;

    #[test]
    fn a_part_that_was_read_is_found_again_without_reading_it() {
        let repo = GixFixture::new();
        let backend = repo.open();
        let guard = backend.lock(|_| {}).unwrap();
        let entity: EntityId = "0".repeat(52).parse().unwrap();
        let record = Record::parse(
            format!(r#"{{"author":"{entity}","entity":"{entity}","lamport":2,"nonce":"00000000000000000000000000","op":"set_body","payload":{{"body":"x"}},"source":"command","ts":1,"type":"task","v":1}}"#)
                .as_bytes(),
        )
        .unwrap();
        let log = Log::build(vec![record]).unwrap();
        let [part @ Entry::Chunk { name, bytes }] = log.entries() else {
            panic!("a short log is one part");
        };
        let blob = backend.write_blob(&guard, bytes).unwrap();
        let tree = backend
            .write_tree(
                &guard,
                vec![trail_backend_gix::Entry {
                    name: name.as_str().as_bytes().to_vec(),
                    mode: BLOB_MODE,
                    id: blob,
                }],
            )
            .unwrap();
        let mut reusable = Reusable::default();
        reusable
            .read(&backend, &"task".parse().unwrap(), entity, tree)
            .unwrap();
        let hex = blob.to_string();
        std::fs::remove_file(repo.path().join("objects").join(&hex[..2]).join(&hex[2..])).unwrap();

        assert_eq!(reusable.find(part), Some(blob));
    }
}
