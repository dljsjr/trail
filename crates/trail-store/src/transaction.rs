use std::{collections::BTreeMap, fmt::Display};

use trail_backend::{Backend, Commit, CommitMeta};
use trail_id::{EntityId, OpId};
use trail_layout::{StoreRef, entity_path};
use trail_name_grammar::TypeName;
use trail_nonce::Nonce;
use trail_op::{CanonicalObject, EntityType, OpKind, Operation, Record, Source};
use trail_prolly::Tail;

use crate::{
    Error, HeldLock, Movement, RefObserver, Snapshot, Store, move_ref, stored_log,
    tree_edits::TreeEdits,
};

pub struct Locked<'a, B: Backend> {
    pub(crate) store: &'a Store<B>,
    pub(crate) lock: HeldLock<'a, B>,
}

pub struct Txn<'a, 'store, B: Backend> {
    locked: &'a Locked<'store, B>,
    snapshot: Snapshot<'store, B>,
    entity_type: EntityType,
    type_name: TypeName,
    pending: BTreeMap<EntityId, Pending<B::Id>>,
}

struct Pending<I> {
    existing: Option<I>,
    tail: Option<Tail>,
    records: Vec<Record>,
}

#[derive(Debug, Clone)]
pub struct NewOperation {
    pub entity_type: EntityType,
    pub kind: OpKind,
    pub payload: CanonicalObject,
    pub author: Option<EntityId>,
    pub source: Source,
    pub ts: u64,
    pub resolves: Vec<OpId>,
    pub meta: Option<CanonicalObject>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Receipt<I> {
    pub name: StoreRef,
    pub old: Option<I>,
    pub new: I,
}

impl<B: Backend> Store<B> {
    /// `waiting` reports what the lock, or a write under it, waits for.
    pub fn lock<'a>(&'a self, waiting: impl Fn(&dyn Display) + 'a) -> Result<Locked<'a, B>, Error> {
        let lock = HeldLock::acquire(&self.backend, waiting)?;
        Ok(Locked { store: self, lock })
    }
}

impl<'store, B: Backend> Locked<'store, B> {
    pub fn txn(&self, ty: EntityType) -> Result<Txn<'_, 'store, B>, Error> {
        let snapshot = self.store.snapshot(ty)?;
        Ok(Txn {
            locked: self,
            snapshot,
            entity_type: ty,
            type_name: ty.as_str().parse().expect("known type names are valid"),
            pending: BTreeMap::new(),
        })
    }
}

impl<B: Backend> Txn<'_, '_, B> {
    /// Stage operations for one entity. `None` starts a new log with a create.
    /// Validate the returned records against payload and domain rules before commit.
    pub fn append(
        &mut self,
        entity: Option<EntityId>,
        ops: Vec<NewOperation>,
    ) -> Result<&[Record], Error> {
        if ops.is_empty() {
            return Err(Error::EmptyAppend);
        }
        let staged = entity.and_then(|id| self.pending.get(&id));
        let (existing, tail) = match (entity, staged) {
            (Some(id), None) => {
                let tree = *self
                    .snapshot
                    .locations
                    .get(&(self.type_name.clone(), id))
                    .ok_or(Error::MissingEntity(id))?;
                (
                    Some(tree),
                    Some(stored_log::tail(self.snapshot.backend, id, tree)?),
                )
            }
            _ => (None, None),
        };
        let last = staged
            .and_then(|pending| pending.records.last())
            .map_or_else(
                || tail.as_ref().map_or(0, Tail::last_lamport),
                Record::lamport,
            );
        let mut target = entity;
        let mut records = Vec::with_capacity(ops.len());
        for (index, op) in ops.into_iter().enumerate() {
            if op.entity_type != self.entity_type {
                return Err(Error::WrongType {
                    expected: self.entity_type,
                    actual: op.entity_type,
                });
            }
            match (op.kind == OpKind::Create, target) {
                (true, Some(existing)) => return Err(Error::CreateOnExistingItem(existing)),
                (false, None) => return Err(Error::ChangeWithoutItem(op.kind)),
                _ => {}
            }
            if op.source.as_str() == Source::Merge.as_str() {
                return Err(Error::MergeAppend);
            }
            let record = Operation {
                entity_type: op.entity_type,
                kind: op.kind,
                entity: target,
                lamport: last + index as u64 + 1,
                author: op.author,
                nonce: Some(Nonce::generate()),
                ts: op.ts,
                source: op.source,
                resolves: op.resolves,
                meta: op.meta,
                payload: op.payload,
            }
            .encode()?;
            target = Some(record.entity());
            records.push(record);
        }
        let id = target.expect("a non-empty append has an entity");
        if entity.is_none()
            && (self.pending.contains_key(&id)
                || self
                    .snapshot
                    .locations
                    .contains_key(&(self.type_name.clone(), id)))
        {
            return Err(Error::EntityExists(id));
        }
        let pending = self.pending.entry(id).or_insert_with(|| Pending {
            existing,
            tail,
            records: Vec::new(),
        });
        let start = pending.records.len();
        pending.records.extend(records);
        Ok(&pending.records[start..])
    }

    pub fn commit(
        self,
        meta: &CommitMeta<'_>,
        observer: &mut dyn RefObserver<B::Id>,
    ) -> Result<Receipt<B::Id>, Error> {
        if self.pending.is_empty() {
            return Err(Error::EmptyTransaction);
        }
        let mut edits = TreeEdits::new();
        for (&entity, pending) in &self.pending {
            let append = trail_prolly::append(pending.tail.as_ref(), &pending.records)?;
            let entity_path = entity_path(&self.type_name, entity);
            let target = edits.descend(entity_path.each_ref().map(String::as_bytes));
            if let Some(graft) = append.graft_root_under {
                target.graft(
                    graft.iter().map(|name| name.as_str().as_bytes()),
                    pending.existing.expect("only existing logs are grafted"),
                );
            }
            for chunk in append.chunks {
                target.blob(
                    chunk.path.iter().map(|name| name.as_str().as_bytes()),
                    chunk.bytes,
                );
            }
        }
        let backend = self.snapshot.backend;
        let lock = &self.locked.lock;
        let guard = &lock.guard;
        let old = self.snapshot.tip;
        let tree = edits.write(backend, guard, self.snapshot.root)?;
        let new = backend
            .write_commit(
                guard,
                Commit {
                    tree,
                    parents: old.into_iter().collect(),
                },
                meta,
            )
            .map_err(Error::backend)?;
        let name = StoreRef::Entity(self.entity_type);
        let appended: Vec<Record> = self
            .pending
            .into_values()
            .flat_map(|pending| pending.records)
            .collect();
        let movement = Movement::Write {
            appended: &appended,
        };
        move_ref(backend, lock, name, old, new, movement, observer)?;
        Ok(Receipt { name, old, new })
    }
}
