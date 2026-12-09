use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Display,
};

use trail_backend_gix::{Commit, CommitMeta};
use trail_id::{EntityId, OpId};
use trail_layout::entity_path;
use trail_nonce::Nonce;
use trail_object_id::ObjectId;
use trail_op::{
    CanonicalObject, EntityType, ImportProvenance, OpKind, Operation, OperationData, Origin,
    Record, SpecInt, Subject, Timestamp,
};
use trail_prolly::Tail;

use crate::{
    Error, HeldLock, Movement, RefObserver, Snapshot, Store, confirm_ref, publish_ref, stored_log,
    tree_edits::TreeEdits,
};

pub struct Locked<'a> {
    pub(crate) store: &'a Store,
    pub(crate) lock: HeldLock<'a>,
}

pub struct Txn<'a, 'store> {
    locked: &'a mut Locked<'store>,
    staging: Staging<'store>,
}

pub struct Staging<'store> {
    snapshot: Snapshot<'store>,
    pending: BTreeMap<(EntityType, EntityId), Pending>,
}

struct Prepared {
    edits: TreeEdits,
    appended: Vec<Record>,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewOrigin {
    Command(EntityId),
    ManualEdit(EntityId),
    CreateIdentity,
    Import {
        author: EntityId,
        provenance: ImportProvenance,
    },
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
            Self::Import { author, provenance } => Origin::Import {
                nonce,
                author,
                provenance,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Receipt {
    pub old: ObjectId,
    pub new: ObjectId,
}

/// The ref has moved, with durability applied as configured. Confirm it
/// before reporting success or letting another transaction use this lock.
#[must_use = "a published change still needs GC confirmation"]
pub struct Published<'a, 'store> {
    locked: &'a mut Locked<'store>,
    receipt: Receipt,
    appended: Vec<Record>,
}

impl Published<'_, '_> {
    pub fn confirm(self, observer: &mut dyn RefObserver) -> Result<Receipt, Error> {
        confirm_ref(
            &self.locked.store.backend,
            &self.locked.lock,
            Some(self.receipt.old),
            self.receipt.new,
            Movement::KnownIntroductions {
                appended: &self.appended,
            },
            observer,
        )?;
        Ok(self.receipt)
    }
}

impl Store {
    /// `waiting` reports what the lock, or a write under it, waits for.
    pub fn lock<'a>(&'a self, waiting: impl Fn(&dyn Display) + 'a) -> Result<Locked<'a>, Error> {
        let lock = HeldLock::acquire(&self.backend, waiting)?;
        Ok(Locked { store: self, lock })
    }

    /// Starts an in-memory plan without taking the writer lock.
    pub fn staging(&self) -> Result<Staging<'_>, Error> {
        Ok(Staging {
            snapshot: self.snapshot()?,
            pending: BTreeMap::new(),
        })
    }
}

impl<'store> Locked<'store> {
    pub fn store(&self) -> &'store Store {
        self.store
    }

    pub fn txn(&mut self) -> Result<Txn<'_, 'store>, Error> {
        let staging = self.store.staging()?;
        Ok(Txn {
            locked: self,
            staging,
        })
    }
}

impl<'a, 'store> Txn<'a, 'store> {
    pub fn staging(&mut self) -> &mut Staging<'store> {
        &mut self.staging
    }

    pub fn append(
        &mut self,
        ty: EntityType,
        entity: Option<EntityId>,
        ops: Vec<NewOperation>,
    ) -> Result<&[Record], Error> {
        self.staging.append(ty, entity, ops)
    }

    /// Advances the ref, without waiting for Git garbage collection.
    pub fn commit(self, meta: &CommitMeta<'_>) -> Result<Published<'a, 'store>, Error> {
        let Snapshot {
            backend,
            tip: old,
            root,
            ..
        } = self.staging.snapshot;
        let Prepared { edits, appended } = self.staging.prepare()?;
        let lock = &self.locked.lock;
        let guard = &lock.guard;
        let tree = edits.write(backend, guard, Some(root))?;
        let new = backend.write_commit(
            guard,
            Commit {
                tree,
                parents: vec![old],
            },
            meta,
        )?;
        publish_ref(backend, guard, Some(old), new)?;
        Ok(Published {
            locked: self.locked,
            receipt: Receipt { old, new },
            appended,
        })
    }
}

impl Staging<'_> {
    pub fn snapshot(&self) -> &Snapshot<'_> {
        &self.snapshot
    }

    pub fn contains(&self, ty: EntityType, entity: EntityId) -> bool {
        self.pending.contains_key(&(ty, entity)) || self.snapshot.contains(ty, entity)
    }

    /// Runs the same tree planning as a commit, without writing it.
    pub fn check(self) -> Result<(), Error> {
        self.prepare().map(|_| ())
    }

    /// Stage operations for one entity. `None` starts a new log with a create.
    /// Validate the returned records against payload and domain rules before commit.
    pub fn append(
        &mut self,
        ty: EntityType,
        entity: Option<EntityId>,
        ops: Vec<NewOperation>,
    ) -> Result<&[Record], Error> {
        let mut ops = ops.into_iter();
        let first = ops.next().ok_or(Error::EmptyAppend)?;
        let staged = entity.and_then(|id| self.pending.get(&(ty, id)));
        let (existing, tail) = match (entity, staged) {
            (Some(id), None) => {
                let tree = self
                    .snapshot
                    .log_id(ty, id)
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
                ty,
                op.kind,
                target.map_or(Subject::Create, Subject::Change),
                op.origin.with_nonce(Nonce::generate()?),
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
            && (self.pending.contains_key(&(ty, id)) || self.snapshot.log_id(ty, id).is_some())
        {
            return Err(Error::EntityExists(id));
        }
        let pending = self.pending.entry((ty, id)).or_insert_with(|| Pending {
            existing,
            tail,
            records: Vec::new(),
        });
        let start = pending.records.len();
        pending.records.extend(records);
        Ok(&pending.records[start..])
    }

    fn prepare(self) -> Result<Prepared, Error> {
        if self.pending.is_empty() {
            return Err(Error::EmptyTransaction);
        }
        let mut edits = TreeEdits::new();
        for (&(ty, entity), pending) in &self.pending {
            let append = trail_prolly::append(pending.tail.as_ref(), &pending.records)?;
            let entity_path = entity_path(ty, entity);
            let target = edits.descend(entity_path.each_ref().map(String::as_bytes))?;
            if let Some(graft) = append.graft_root_under {
                target.graft(
                    graft.iter().map(|name| name.as_str().as_bytes()),
                    pending.existing.ok_or(Error::MissingEntity(entity))?,
                )?;
            }
            for chunk in append.chunks {
                target.blob(
                    chunk.path.iter().map(|name| name.as_str().as_bytes()),
                    chunk.bytes,
                )?;
            }
        }
        let appended = self
            .pending
            .into_values()
            .flat_map(|pending| pending.records)
            .collect();
        Ok(Prepared { edits, appended })
    }
}

#[cfg(test)]
mod tests {
    use trail_testkit::GixFixture;

    use super::*;

    const META: CommitMeta<'static> = CommitMeta {
        name: "Store Writer",
        email: "writer@example.com",
        seconds: 100,
        message: "Import legacy data",
    };

    fn preview(store: &Store) -> Result<(), Error> {
        let mut staging = store.staging()?;
        staging.append(
            EntityType::Identity,
            None,
            vec![NewOperation {
                kind: OpKind::Create,
                payload: CanonicalObject::from_bytes(br#"{"fields":{"name":"Writer"}}"#).unwrap(),
                origin: NewOrigin::CreateIdentity,
                ts: Timestamp::EPOCH,
                resolves: BTreeSet::new(),
            }],
        )?;
        staging.check()
    }

    fn object_files(directory: &std::path::Path) -> BTreeSet<std::path::PathBuf> {
        let mut files = BTreeSet::new();
        for entry in directory.read_dir().unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                files.extend(object_files(&entry.path()));
            } else {
                files.insert(entry.path());
            }
        }
        files
    }

    #[test]
    fn a_preview_leaves_the_ref_objects_and_writer_state_untouched() {
        let fixture = GixFixture::new();
        let store = Store::init(fixture.open(), &META, |_| {}, &mut ()).unwrap();
        let writer_state = fixture.path().join("trail");
        std::fs::remove_dir_all(&writer_state).unwrap();
        let objects = fixture.path().join("objects");
        let old_objects = object_files(&objects);
        let old = store.tip().unwrap();

        preview(&store).unwrap();

        assert_eq!(store.tip().unwrap(), old);
        assert_eq!(object_files(&objects), old_objects);
        assert!(!writer_state.exists());
    }
}
