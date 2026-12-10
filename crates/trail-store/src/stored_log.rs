use std::collections::{BTreeMap, BTreeSet};

use trail_backend_gix::{BLOB_MODE, Git, Objects, TREE_MODE};
use trail_id::{EntityId, OpId};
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

/// The parts an input log already holds, so a merge can keep their object IDs
/// without writing them again.
pub(crate) struct ReusableParts {
    entries: Vec<Entry>,
    by_name: PartIndex,
}

type PartIndex = BTreeMap<ChunkName, Vec<Part>>;

struct Part {
    id: ObjectId,
    parents: Vec<usize>,
    offset: usize,
}

impl ReusableParts {
    pub(crate) fn find(&self, entry: &Entry) -> Option<ObjectId> {
        self.by_name.get(entry.name())?.iter().find_map(|part| {
            let mut siblings = self.entries.as_slice();
            for &offset in &part.parents {
                let Entry::Index { entries, .. } = siblings.get(offset)? else {
                    return None;
                };
                siblings = entries;
            }
            (siblings.get(part.offset)? == entry).then_some(part.id)
        })
    }
}

/// Reconstructs the parts from a checked log's records and reads only their IDs.
pub(crate) fn reusable_parts(backend: &Git, log: &StoredLog) -> Result<ReusableParts, Error> {
    let build = || -> Result<_, Error> {
        let entries = Log::canonical_entries(&log.records)?;
        let mut by_name = PartIndex::new();
        collect_parts(
            &backend.objects(),
            log.tree,
            &entries,
            &mut Vec::new(),
            &mut by_name,
        )?;
        Ok(ReusableParts { entries, by_name })
    };
    build().map_err(|source| log_error(log.entity, log.tree, source))
}

fn collect_parts(
    objects: &Objects<'_>,
    tree: ObjectId,
    entries: &[Entry],
    parents: &mut Vec<usize>,
    by_name: &mut PartIndex,
) -> Result<(), Error> {
    let children = read_node(objects, tree)?;
    if children.len() != entries.len() {
        return Err(trail_prolly::Error::NonCanonical.into());
    }
    for (offset, (child, entry)) in children.into_iter().zip(entries).enumerate() {
        if &child.name != entry.name() {
            return Err(trail_prolly::Error::NonCanonical.into());
        }
        match (child.kind, entry) {
            (Kind::Chunk, Entry::Chunk { .. }) => {}
            (Kind::Index, Entry::Index { entries, .. }) => {
                parents.push(offset);
                collect_parts(objects, child.id, entries, parents, by_name)?;
                parents.pop();
            }
            _ => return Err(trail_prolly::Error::NonCanonical.into()),
        }
        by_name.entry(child.name).or_default().push(Part {
            id: child.id,
            parents: parents.clone(),
            offset,
        });
    }
    Ok(())
}

pub(crate) fn read(backend: &Git, entity: EntityId, tree: ObjectId) -> Result<StoredLog, Error> {
    let read = || -> Result<_, Error> {
        let entries = read_entries(&backend.objects(), tree)?;
        let records = Log::read(&entries)?;
        Ok(StoredLog {
            entity,
            records,
            tree,
        })
    };
    read().map_err(|source| log_error(entity, tree, source))
}

/// The records of a changed log that its old tree doesn't hold.
pub(crate) fn added(objects: &Objects<'_>, log: &ChangedLog) -> Result<Vec<Record>, Error> {
    let read = || -> Result<_, Error> {
        let Differing { fresh, stale } = differing_chunks(objects, log.old, log.new)?;
        let held: BTreeSet<OpId> = records(objects, &stale)?.iter().map(Record::id).collect();
        let mut added = records(objects, &fresh)?;
        added.retain(|record| !held.contains(&record.id()));
        Ok(added)
    };
    read().map_err(|source| log_error(log.entity, log.new, source))
}

/// The history parts that only one of two log trees holds.
pub(crate) struct Differing {
    pub fresh: Vec<Child>,
    pub stale: Vec<Child>,
}

/// A subtree that both logs hold is not read, at whatever level it is.
pub(crate) fn differing_chunks(
    objects: &Objects<'_>,
    old: Option<ObjectId>,
    new: ObjectId,
) -> Result<Differing, Error> {
    let new_height = height(objects, new)?;
    let old_height = old.map(|tree| height(objects, tree)).transpose()?;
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
            fresh = ids(children(objects, &fresh)?);
            stale = ids(children(objects, &stale)?);
        }
    }
    let (mut fresh, mut stale) = (children(objects, &fresh)?, children(objects, &stale)?);
    drop_shared(&mut fresh, &mut stale, |child| child.id);
    Ok(Differing { fresh, stale })
}

/// The number of tree levels of a log, down to its history parts.
fn height(objects: &Objects<'_>, tree: ObjectId) -> Result<usize, Error> {
    let first = read_node(objects, tree)?
        .into_iter()
        .next()
        .ok_or_else(|| Error::EmptyTree(tree))?;
    Ok(match first.kind {
        Kind::Chunk => 1,
        Kind::Index => 1 + height(objects, first.id)?,
    })
}

fn children(objects: &Objects<'_>, trees: &[ObjectId]) -> Result<Vec<Child>, Error> {
    let mut children = Vec::new();
    for &tree in trees {
        children.extend(read_node(objects, tree)?);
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

fn records(objects: &Objects<'_>, chunks: &[Child]) -> Result<Vec<Record>, Error> {
    let mut records = Vec::new();
    for chunk in chunks {
        let bytes = objects.blob(chunk.id)?;
        records.extend(trail_prolly::read_chunk(&chunk.name, &bytes)?);
    }
    Ok(records)
}

fn read_entries(objects: &Objects<'_>, tree: ObjectId) -> Result<Vec<Entry>, Error> {
    read_node(objects, tree)?
        .into_iter()
        .map(|child| {
            Ok(match child.kind {
                Kind::Chunk => Entry::Chunk {
                    name: child.name,
                    bytes: objects.blob(child.id)?,
                },
                Kind::Index => Entry::Index {
                    name: child.name,
                    entries: read_entries(objects, child.id)?,
                },
            })
        })
        .collect()
}

pub(crate) fn tail(backend: &Git, entity: EntityId, root: ObjectId) -> Result<Tail, Error> {
    let read = || -> Result<_, Error> {
        let mut spine = Vec::new();
        let mut at = root;
        loop {
            let children = read_node(&backend.objects(), at)?;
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
    read().map_err(|source| log_error(entity, root, source))
}

pub(crate) fn log_error(entity: EntityId, tree: ObjectId, source: Error) -> Error {
    match source {
        Error::Newer(_) => source,
        source => Error::InvalidLog {
            entity,
            tree,
            source: Box::new(source),
        },
    }
}

pub(crate) fn read_node(objects: &Objects<'_>, tree: ObjectId) -> Result<Vec<Child>, Error> {
    objects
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
    fn a_checked_log_supplies_reusable_parts_without_reopening_its_chunks() {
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
        let blob = backend.write_blob(&guard, bytes.as_slice()).unwrap();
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
        let checked = read(&backend, entity, tree).unwrap();
        let hex = blob.to_string();
        std::fs::remove_file(repo.path().join("objects").join(&hex[..2]).join(&hex[2..])).unwrap();

        let reusable = reusable_parts(&backend, &checked).unwrap();

        assert_eq!(reusable.find(part), Some(blob));
    }
}
