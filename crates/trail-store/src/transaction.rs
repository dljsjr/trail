use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Display,
};

use trail_backend_gix::{Commit, CommitMeta};
use trail_id::{EntityId, OpId};
use trail_layout::{StoreRef, entity_path};
use trail_nonce::Nonce;
use trail_object_id::ObjectId;
use trail_op::{
    CanonicalObject, EntityType, OpKind, Operation, OperationData, Origin, Record, SpecInt,
    Subject, Timestamp,
};
use trail_prolly::Tail;

use crate::{
    Error, HeldLock, Movement, RefObserver, Snapshot, Store, move_ref, stored_log,
    tree_edits::TreeEdits,
};

pub struct Locked<'a> {
    pub(crate) store: &'a Store,
    pub(crate) lock: HeldLock<'a>,
}

pub struct Txn<'a, 'store> {
    locked: &'a Locked<'store>,
    snapshot: Snapshot<'store>,
    entity_type: EntityType,
    pending: BTreeMap<EntityId, Pending>,
}

struct Pending {
    existing: Option<ObjectId>,
    tail: Option<Tail>,
    records: Vec<Record>,
}

#[derive(Debug, Clone)]
pub struct NewOperation {
    pub kind: OpKind,
    pub payload: CanonicalObject,
    pub origin: NewOrigin,
    pub ts: Timestamp,
    pub resolves: BTreeSet<OpId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewOrigin {
    Command(EntityId),
    ManualEdit(EntityId),
    CreateIdentity,
}

impl NewOrigin {
    fn with_nonce(self, nonce: Nonce) -> Origin {
        use trail_op::Author;
        match self {
            Self::Command(author) => Origin::Command {
                nonce,
                author: Author::Identity(author),
            },
            Self::ManualEdit(author) => Origin::ManualEdit {
                nonce,
                author: Author::Identity(author),
            },
            Self::CreateIdentity => Origin::Command {
                nonce,
                author: Author::ThisIdentity,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Receipt {
    pub name: StoreRef,
    pub old: Option<ObjectId>,
    pub new: ObjectId,
}

impl Store {
    /// `waiting` reports what the lock, or a write under it, waits for.
    pub fn lock<'a>(&'a self, waiting: impl Fn(&dyn Display) + 'a) -> Result<Locked<'a>, Error> {
        let lock = HeldLock::acquire(&self.backend, waiting)?;
        Ok(Locked { store: self, lock })
    }
}

impl<'store> Locked<'store> {
    /// The store that is locked.
    pub fn store(&self) -> &'store Store {
        self.store
    }

    pub fn txn(&self, ty: EntityType) -> Result<Txn<'_, 'store>, Error> {
        let snapshot = self.store.snapshot(ty)?;
        Ok(Txn {
            locked: self,
            snapshot,
            entity_type: ty,
            pending: BTreeMap::new(),
        })
    }
}

impl Txn<'_, '_> {
    /// Stage operations for one entity. `None` starts a new log with a create.
    /// Validate the returned records against payload and domain rules before commit.
    pub fn append(
        &mut self,
        entity: Option<EntityId>,
        ops: Vec<NewOperation>,
    ) -> Result<&[Record], Error> {
        let mut ops = ops.into_iter();
        let first = ops.next().ok_or(Error::EmptyAppend)?;
        let staged = entity.and_then(|id| self.pending.get(&id));
        let (existing, tail) = match (entity, staged) {
            (Some(id), None) => {
                let tree = *self
                    .snapshot
                    .locations
                    .get(&id)
                    .ok_or(Error::MissingEntity(id))?;
                (
                    Some(tree),
                    Some(stored_log::tail(self.snapshot.backend, id, tree)?),
                )
            }
            _ => (None, None),
        };
        let mut last = staged
            .and_then(|pending| pending.records.last())
            .map_or_else(
                || tail.as_ref().map_or(0, Tail::last_lamport),
                Record::lamport,
            );
        let mut stage = |target: Option<EntityId>, op: NewOperation| -> Result<Record, Error> {
            let lamport = SpecInt::try_from(last + 1)?;
            last = lamport.get();
            let operation = Operation::new(
                self.entity_type,
                op.kind,
                target.map_or(Subject::Create, Subject::Change),
                op.origin.with_nonce(Nonce::generate()),
                OperationData {
                    lamport,
                    ts: op.ts,
                    resolves: op.resolves,
                    payload: op.payload,
                },
            )
            .map_err(|error| match error {
                trail_op::Error::CreateHasEntity(existing) => Error::CreateOnExistingItem(existing),
                trail_op::Error::ChangeHasNoEntity(kind) => Error::ChangeWithoutItem(kind),
                error => Error::Encode(error),
            })?;
            Ok(operation.encode()?)
        };
        let first = stage(entity, first)?;
        let id = first.entity();
        let mut records = vec![first];
        for op in ops {
            records.push(stage(Some(id), op)?);
        }
        if entity.is_none()
            && (self.pending.contains_key(&id) || self.snapshot.locations.contains_key(&id))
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
        observer: &mut dyn RefObserver,
    ) -> Result<Receipt, Error> {
        if self.pending.is_empty() {
            return Err(Error::EmptyTransaction);
        }
        let mut edits = TreeEdits::new();
        for (&entity, pending) in &self.pending {
            let append = trail_prolly::append(pending.tail.as_ref(), &pending.records)?;
            let entity_path = entity_path(self.entity_type, entity);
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
        let new = backend.write_commit(
            guard,
            Commit {
                tree,
                parents: old.into_iter().collect(),
            },
            meta,
        )?;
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
