use std::{collections::BTreeMap, fmt::Display};

use trail_backend::{Backend, Commit, CommitMeta};
use trail_id::EntityId;
use trail_layout::{StoreRef, entity_path};
use trail_name::TypeName;
use trail_op::{EntityType, Form, OpKind, Record};
use trail_prolly::Tail;

use crate::{Error, RefObserver, Snapshot, Store, move_ref, stored_log, tree_edits::TreeEdits};

pub struct Locked<'a, B: Backend> {
    store: &'a Store<B>,
    guard: B::Guard<'a>,
}

pub struct Txn<'a, 'store, B: Backend> {
    lock: &'a Locked<'store, B>,
    snapshot: Snapshot<'store, B>,
    entity_type: EntityType,
    pending: BTreeMap<EntityId, Vec<Record>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Receipt<I> {
    pub name: StoreRef,
    pub old: Option<I>,
    pub new: I,
}

impl<B: Backend> Store<B> {
    pub fn lock(&self, waiting: impl FnOnce(&dyn Display)) -> Result<Locked<'_, B>, Error> {
        let guard = self.backend.lock(waiting).map_err(Error::backend)?;
        Ok(Locked { store: self, guard })
    }
}

impl<'store, B: Backend> Locked<'store, B> {
    pub fn txn(&self, ty: EntityType) -> Result<Txn<'_, 'store, B>, Error> {
        let snapshot = self.store.snapshot(ty)?;
        Ok(Txn {
            lock: self,
            snapshot,
            entity_type: ty,
            pending: BTreeMap::new(),
        })
    }
}

impl<B: Backend> Txn<'_, '_, B> {
    /// Stage an ordered batch for one entity. The board validates payloads and
    /// checks that existing operations are understood before it appends.
    pub fn append(&mut self, records: &[Record]) -> Result<(), Error> {
        let entity = records.first().ok_or(Error::EmptyAppend)?.entity();
        for record in records {
            if !matches!(record.form(), Form::Understood(_)) {
                return Err(Error::UnknownRecord(record.id()));
            }
            if record.entity() != entity || record.entity_type() != self.entity_type.as_str() {
                return Err(Error::WrongRecord(record.id()));
            }
        }
        self.pending
            .entry(entity)
            .or_default()
            .extend_from_slice(records);
        Ok(())
    }

    pub fn commit(
        self,
        meta: &CommitMeta<'_>,
        observer: &mut dyn RefObserver<B::Id>,
    ) -> Result<Receipt<B::Id>, Error> {
        if self.pending.is_empty() {
            return Err(Error::EmptyTransaction);
        }
        let ty: TypeName = self
            .entity_type
            .as_str()
            .parse()
            .expect("known type names are valid");
        let mut edits = TreeEdits::new();
        for (&entity, records) in &self.pending {
            let existing = self.snapshot.locations.get(&(ty.clone(), entity)).copied();
            let tail = existing
                .map(|tree| stored_log::tail(self.snapshot.backend, entity, tree))
                .transpose()?;
            check_append(tail.as_ref(), records)?;
            let append = trail_prolly::append(tail.as_ref(), records)?;
            let entity_path = entity_path(&ty, entity);
            let target = edits.descend(entity_path.each_ref().map(String::as_bytes));
            if let Some(graft) = append.graft_root_under {
                target.graft(
                    graft.iter().map(|name| name.as_str().as_bytes()),
                    existing.expect("only existing logs are grafted"),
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
        let guard = &self.lock.guard;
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
        let appended: Vec<Record> = self.pending.into_values().flatten().collect();
        move_ref(backend, guard, name, old, new, &appended, observer)?;
        Ok(Receipt { name, old, new })
    }
}

fn check_append(tail: Option<&Tail>, records: &[Record]) -> Result<(), Error> {
    let last = tail.map_or(0, Tail::last_lamport);
    for (i, record) in records.iter().enumerate() {
        let Form::Understood(op) = record.form() else {
            unreachable!("an append stages only understood records");
        };
        if (op.kind == OpKind::Create) != (tail.is_none() && i == 0) {
            return Err(Error::UnexpectedCreate(record.id()));
        }
        let expected = last + i as u64 + 1;
        if record.lamport() != expected {
            return Err(Error::Lamport {
                record: record.id(),
                expected,
                actual: record.lamport(),
            });
        }
    }
    Ok(())
}
