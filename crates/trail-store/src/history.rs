use std::collections::{BTreeSet, HashMap, hash_map::Entry};

use trail_backend_gix::{Commit, Objects};
use trail_id::{EntityId, OpId};
use trail_layout::entity_path;
use trail_object_id::ObjectId;
use trail_op::{EntityType, Record};
use trail_prolly::{ChunkName, Log};

use crate::{
    Error, Store, StoredLog, snapshot,
    stored_log::{self, Child, Differing, Kind, log_error, read_node},
};

/// A history walk that reads only one entity's log.
pub struct EntityHistory<'a> {
    objects: &'a Objects<'a>,
    kind: EntityType,
    entity: EntityId,
    chunks: HashMap<ObjectId, BTreeSet<OpId>>,
}

pub struct EntityCommit {
    pub log: Option<EntityLog>,
    pub parents: Vec<ObjectId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntityLog(ObjectId);

impl Store {
    pub fn with_entity_history<T>(
        &self,
        kind: EntityType,
        entity: EntityId,
        read: impl FnOnce(EntityHistory<'_>) -> T,
    ) -> T {
        self.backend.with_cached_history(|objects| {
            read(EntityHistory {
                objects,
                kind,
                entity,
                chunks: HashMap::new(),
            })
        })
    }
}

impl EntityHistory<'_> {
    pub fn commit(&self, id: ObjectId) -> Result<EntityCommit, Error> {
        let Commit { mut tree, parents } = self.objects.commit(id)?;
        let path = entity_path(self.kind, self.entity);
        for part in path.components() {
            let entries = snapshot::entries(self.objects, tree)?;
            let Some(entry) = snapshot::named(&entries, part.as_bytes()) else {
                return Ok(EntityCommit { log: None, parents });
            };
            snapshot::require_directory(tree, entry)?;
            tree = entry.id;
        }
        Ok(EntityCommit {
            log: Some(EntityLog(tree)),
            parents,
        })
    }

    /// Operations in `after` that `before` does not hold. Equal log trees need no read.
    pub fn additions(
        &mut self,
        before: EntityLog,
        after: EntityLog,
    ) -> Result<BTreeSet<OpId>, Error> {
        if before == after {
            return Ok(BTreeSet::new());
        }
        let entity = self.entity;
        let mut read = || -> Result<_, Error> {
            let Differing { fresh, stale } =
                stored_log::differing_chunks(self.objects, Some(before.0), after.0)?;
            let mut known = BTreeSet::new();
            for part in stale {
                known.extend(self.ids(&part)?);
            }
            let mut added = BTreeSet::new();
            for part in fresh {
                added.extend(self.ids(&part)?.difference(&known));
            }
            Ok(added)
        };
        read().map_err(|source| log_error(entity, after.0, source))
    }

    /// Reuses the contents of checked tip logs when visiting their history parts.
    pub fn seed(&mut self, tip: &StoredLog) -> Result<(), Error> {
        let tree = tip.object_id();
        let mut seed = || -> Result<(), Error> {
            let mut expected = Log::chunk_members(&tip.records);
            let mut pending: Vec<_> = read_node(self.objects, tree)?.into_iter().rev().collect();
            while let Some(part) = pending.pop() {
                if part.kind == Kind::Index {
                    pending.extend(read_node(self.objects, part.id)?.into_iter().rev());
                    continue;
                }
                let Some((_, ids)) = expected.next().filter(|(name, _)| *name == part.name) else {
                    return Err(trail_prolly::Error::NonCanonical.into());
                };
                self.chunks
                    .entry(part.id)
                    .or_insert_with(|| ids.into_iter().collect());
            }
            if expected.next().is_some() {
                return Err(trail_prolly::Error::NonCanonical.into());
            }
            Ok(())
        };
        seed().map_err(|source| log_error(tip.entity, tree, source))
    }

    pub fn contains(&mut self, log: EntityLog, record: &Record) -> Result<bool, Error> {
        let key = ChunkName::new(record.lamport(), record.id());
        let entity = self.entity;
        let mut read = || -> Result<bool, Error> {
            let Some(chunk) = self.chunk_at(log.0, &key, true)? else {
                return Ok(false);
            };
            if self.ids(&chunk)?.contains(&record.id()) {
                return Ok(true);
            }
            // A name contains only a prefix of the ID. If the record shares
            // a boundary's name, it can still be just before that boundary.
            if chunk.name == key
                && let Some(previous) = self.chunk_at(log.0, &key, false)?
            {
                return Ok(self.ids(&previous)?.contains(&record.id()));
            }
            Ok(false)
        };
        read().map_err(|source| log_error(entity, log.0, source))
    }

    fn chunk_at(
        &self,
        mut tree: ObjectId,
        key: &ChunkName,
        inclusive: bool,
    ) -> Result<Option<Child>, Error> {
        loop {
            let mut children = read_node(self.objects, tree)?;
            let bound = children
                .partition_point(|child| child.name < *key || (inclusive && child.name == *key));
            children.truncate(bound);
            let Some(child) = children.pop() else {
                return Ok(None);
            };
            match child.kind {
                Kind::Chunk => return Ok(Some(child)),
                Kind::Index => tree = child.id,
            }
        }
    }

    fn ids(&mut self, chunk: &Child) -> Result<&BTreeSet<OpId>, Error> {
        Ok(match self.chunks.entry(chunk.id) {
            Entry::Occupied(ids) => ids.into_mut(),
            Entry::Vacant(slot) => {
                let bytes = self.objects.blob(chunk.id)?;
                let records = trail_prolly::read_chunk(&chunk.name, &bytes)?;
                slot.insert(records.into_iter().map(|record| record.id()).collect())
            }
        })
    }
}
