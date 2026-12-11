use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet, btree_map::Entry},
    fmt::Display,
    iter,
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
    Error, Head, HeldLock, Snapshot, Store, StoredLog, confirm_ref, publish_ref,
    snapshot::staged_locations, stored_log, tree_edits::TreeEdits,
};

pub struct Locked<'a> {
    pub(crate) store: &'a Store,
    pub(crate) lock: HeldLock<'a>,
}

pub struct Txn<'a, 'store> {
    locked: &'a mut Locked<'store>,
    staging: Staging<'store>,
}

/// A staged tree ready for checks before the ref moves.
pub struct PreparedTxn<'a, 'store> {
    locked: &'a mut Locked<'store>,
    old: ObjectId,
    tree: ObjectId,
    changes: Vec<StagedEntry>,
}

struct StagedEntry {
    kind: EntityType,
    entity: EntityId,
    added: usize,
}

struct PreparedParts {
    edits: TreeEdits,
    changes: Vec<StagedEntry>,
}

/// An exact history in the prepared tree and the count of new records in it.
pub struct StagedLog {
    kind: EntityType,
    added: usize,
    log: StoredLog,
}

impl StagedLog {
    pub fn into_parts(self) -> (EntityType, usize, StoredLog) {
        (self.kind, self.added, self.log)
    }
}

pub struct Staging<'store> {
    head: Head<'store>,
    snapshot: OnceCell<Snapshot<'store>>,
    pending: BTreeMap<(EntityType, EntityId), Pending>,
    scope: Scope,
}

enum Scope {
    Board,
    Projects,
}

struct Pending {
    base: Base,
    batch: Batch,
}

enum Base {
    New,
    Existing { tree: ObjectId, tail: Tail },
}

struct Batch {
    first: Record,
    rest: Vec<Record>,
}

/// A nonempty batch that staged successfully for one entity.
#[derive(Debug)]
pub struct Appended<'a> {
    first: &'a Record,
    rest: &'a [Record],
}

impl Appended<'_> {
    pub fn entity(&self) -> EntityId {
        self.first.entity()
    }

    pub fn first(&self) -> &Record {
        self.first
    }

    pub fn records(&self) -> impl Iterator<Item = &Record> {
        iter::once(self.first).chain(self.rest)
    }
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
}

impl Published<'_, '_> {
    pub fn confirm(self) -> Result<Receipt, Error> {
        confirm_ref(
            &self.locked.store.backend,
            &self.locked.lock,
            self.receipt.new,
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
        Ok(Staging::new(self.head()?, Scope::Board))
    }
}

impl<'store> Locked<'store> {
    pub fn head(&self) -> Result<Head<'store>, Error> {
        self.store.head()
    }

    pub fn txn(&mut self) -> Result<Txn<'_, 'store>, Error> {
        self.txn_at(self.store.tip()?)
    }

    /// Plans against the same immutable tip as a caller's checked view.
    pub fn txn_at(&mut self, tip: ObjectId) -> Result<Txn<'_, 'store>, Error> {
        let staging = Staging::new(Head::read(&self.store.backend, tip)?, Scope::Board);
        Ok(Txn {
            locked: self,
            staging,
        })
    }

    /// Opens a transaction that can change projects and identities, not tasks.
    pub fn project_txn(&mut self) -> Result<Txn<'_, 'store>, Error> {
        let staging = Staging::new(self.store.head()?, Scope::Projects);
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
    ) -> Result<Appended<'_>, Error> {
        self.staging.append(ty, entity, ops)
    }

    /// Advances the ref, without waiting for Git garbage collection.
    pub fn commit(self, meta: &CommitMeta<'_>) -> Result<Published<'a, 'store>, Error> {
        self.prepare()?.publish(meta)
    }

    /// Writes the staged tree without moving the ref. If the caller refuses
    /// the change, Git can collect the unreachable objects later.
    pub fn prepare(self) -> Result<PreparedTxn<'a, 'store>, Error> {
        let backend = self.staging.head.backend;
        let old = self.staging.head.tip();
        let root = self.staging.head.tree();
        let PreparedParts { edits, changes } = self.staging.prepare()?;
        let tree = edits.write(backend, &self.locked.lock.guard, root)?;
        Ok(PreparedTxn {
            locked: self.locked,
            old,
            tree,
            changes,
        })
    }
}

impl<'a, 'store> PreparedTxn<'a, 'store> {
    pub fn contains_staged(&self, kind: EntityType, entity: EntityId) -> bool {
        self.changes
            .binary_search_by_key(&(kind, entity), |entry| (entry.kind, entry.entity))
            .is_ok()
    }

    /// Reads just the logs changed by this transaction, from its final tree.
    pub fn staged_logs(
        &self,
    ) -> Result<impl Iterator<Item = Result<StagedLog, Error>> + '_, Error> {
        let entities = self
            .changes
            .iter()
            .map(|change| (change.kind, change.entity));
        let locations = staged_locations(&self.locked.store.backend, self.tree, entities)?;
        Ok(locations
            .into_iter()
            .zip(&self.changes)
            .map(|(location, change)| {
                Ok(StagedLog {
                    kind: change.kind,
                    added: change.added,
                    log: location.read()?,
                })
            }))
    }

    /// Advances the ref after the caller accepts the staged histories.
    pub fn publish(self, meta: &CommitMeta<'_>) -> Result<Published<'a, 'store>, Error> {
        let backend = &self.locked.store.backend;
        let guard = &self.locked.lock.guard;
        let old = self.old;
        let new = backend.write_commit(
            guard,
            Commit {
                tree: self.tree,
                parents: vec![old],
            },
            meta,
        )?;
        publish_ref(backend, guard, Some(old), new)?;
        Ok(Published {
            locked: self.locked,
            receipt: Receipt { old, new },
        })
    }
}

impl<'store> Staging<'store> {
    fn new(head: Head<'store>, scope: Scope) -> Self {
        Self {
            head,
            snapshot: OnceCell::new(),
            pending: BTreeMap::new(),
            scope,
        }
    }

    pub fn snapshot(&self) -> Result<&Snapshot<'_>, Error> {
        if let Some(snapshot) = self.snapshot.get() {
            return Ok(snapshot);
        }
        let snapshot = match self.scope {
            Scope::Board => self.head.snapshot()?,
            Scope::Projects => self.head.project_snapshot()?,
        };
        Ok(self.snapshot.get_or_init(|| snapshot))
    }

    pub fn contains_staged(&self, ty: EntityType, entity: EntityId) -> bool {
        self.pending.contains_key(&(ty, entity))
    }

    /// Checks such as a dry run can inspect the appended operations without writing them.
    pub fn appended(&self) -> impl Iterator<Item = (EntityType, Appended<'_>)> {
        self.pending
            .iter()
            .map(|((kind, _), pending)| (*kind, pending.batch.appended()))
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
    ) -> Result<Appended<'_>, Error> {
        if matches!(self.scope, Scope::Projects) && ty == EntityType::Task {
            return Err(Error::TaskInProjectTransaction);
        }
        let mut ops = ops.into_iter();
        let first = ops.next().ok_or(Error::EmptyAppend)?;
        let stage = |last| Batch::stage(ty, entity, last, first, ops);
        let pending = match entity {
            Some(id) => match self.pending.entry((ty, id)) {
                Entry::Occupied(entry) => {
                    let pending = entry.into_mut();
                    let batch = stage(pending.batch.last().lamport())?;
                    return Ok(pending.batch.extend(batch));
                }
                Entry::Vacant(entry) => {
                    let tree = self
                        .head
                        .log_location(ty, id)?
                        .ok_or(Error::MissingEntity(id))?
                        .object_id();
                    let tail = stored_log::tail(self.head.backend, id, tree)?;
                    let batch = stage(tail.last_lamport())?;
                    entry.insert(Pending {
                        base: Base::Existing { tree, tail },
                        batch,
                    })
                }
            },
            None => {
                let batch = stage(0)?;
                let id = batch.first.entity();
                if self.head.log_location(ty, id)?.is_some() {
                    return Err(Error::EntityExists(id));
                }
                let Entry::Vacant(entry) = self.pending.entry((ty, id)) else {
                    return Err(Error::EntityExists(id));
                };
                entry.insert(Pending {
                    base: Base::New,
                    batch,
                })
            }
        };
        Ok(pending.batch.appended())
    }

    fn prepare(self) -> Result<PreparedParts, Error> {
        if self.pending.is_empty() {
            return Err(Error::EmptyTransaction);
        }
        let mut edits = TreeEdits::new();
        let mut changes = Vec::with_capacity(self.pending.len());
        for ((ty, entity), Pending { base, batch }) in self.pending {
            let mut records = Vec::with_capacity(batch.rest.len() + 1);
            records.push(batch.first);
            records.extend(batch.rest);
            changes.push(StagedEntry {
                kind: ty,
                entity,
                added: records.len(),
            });
            let entity_path = entity_path(ty, entity);
            let target = edits.descend(entity_path.components().map(str::as_bytes))?;
            let append = match base {
                Base::New => trail_prolly::append(None, &records)?,
                Base::Existing { tree, tail } => {
                    let append = trail_prolly::append(Some(tail), &records)?;
                    if let Some(graft) = &append.graft_root_under {
                        target
                            .graft_under(graft.iter().map(|name| name.as_str().as_bytes()), tree)?;
                    }
                    append
                }
            };
            for chunk in append.chunks {
                target
                    .descend(chunk.parents.iter().map(|name| name.as_str().as_bytes()))?
                    .blob(chunk.name.as_str().as_bytes(), chunk.bytes);
            }
        }
        Ok(PreparedParts { edits, changes })
    }
}

impl Batch {
    fn stage(
        ty: EntityType,
        entity: Option<EntityId>,
        mut last: u64,
        first: NewOperation,
        rest: impl Iterator<Item = NewOperation>,
    ) -> Result<Self, Error> {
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
        let entity = first.entity();
        let rest = rest
            .map(|op| stage(Some(entity), op))
            .collect::<Result<_, _>>()?;
        Ok(Self { first, rest })
    }

    fn last(&self) -> &Record {
        self.rest.last().unwrap_or(&self.first)
    }

    fn appended(&self) -> Appended<'_> {
        Appended {
            first: &self.first,
            rest: &self.rest,
        }
    }

    fn extend(&mut self, batch: Self) -> Appended<'_> {
        let start = self.rest.len();
        self.rest.push(batch.first);
        self.rest.extend(batch.rest);
        Appended {
            first: &self.rest[start],
            rest: &self.rest[start + 1..],
        }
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
        let store = Store::init(fixture.open(), &META, |_| {}).unwrap();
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
