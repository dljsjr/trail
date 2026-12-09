use std::{collections::BTreeSet, fmt};

use trail_backend_gix::{Commit, CommitMeta};
use trail_id::{EntityId, OpId};
use trail_layout::entity_path;
use trail_object_id::ObjectId;
use trail_op::{EntityType, Record};
use trail_prolly::{Entry, Log};
use trail_recovery::Classified;

use crate::{
    Error, Locked, Movement, Receipt, RefObserver, Snapshot, Store, StoredLog, move_ref, shared,
    snapshot::changed_logs, stored_log, tree_edits::TreeEdits,
};

#[derive(Debug)]
pub enum Integration<'a> {
    Unchanged,
    FastForwarded(Receipt),
    /// Both histories have changes. Only a merge commit takes them in, and
    /// only a commit needs an author.
    Diverged(PendingMerge<'a>),
}

/// The combined histories of a diverged ref. The ref moves when they are
/// committed.
pub struct PendingMerge<'a> {
    locked: &'a Locked<'a>,
    local: ObjectId,
    tracking: ObjectId,
    local_tree: ObjectId,
    edits: TreeEdits,
}

impl fmt::Debug for PendingMerge<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PendingMerge")
            .field("local", &self.local)
            .field("tracking", &self.tracking)
            .finish_non_exhaustive()
    }
}

impl PendingMerge<'_> {
    /// Writes the merge commit and moves the ref to it.
    pub fn commit(
        self,
        author: &MergeAuthor,
        moved: &mut dyn RefObserver,
    ) -> Result<Receipt, Error> {
        let backend = &self.locked.store.backend;
        let guard = &self.locked.lock.guard;
        let meta = CommitMeta {
            name: &author.name,
            email: &author.email,
            seconds: author.seconds,
            message: "Merge Trail data",
        };
        let tree = self.edits.write(backend, guard, Some(self.local_tree))?;
        let new = backend.write_commit(
            guard,
            Commit {
                tree,
                parents: vec![self.local, self.tracking],
            },
            &meta,
        )?;
        self.locked.advance(self.local, new, moved)
    }
}

pub struct MergeAuthor {
    pub name: String,
    pub email: String,
    pub seconds: i64,
}

pub struct MergeLog<'a> {
    pub entity_type: EntityType,
    pub entity: EntityId,
    pub tips: [ObjectId; 2],
    /// The records of both sides, in no particular order.
    pub records: &'a [Record],
    pub added: [&'a BTreeSet<OpId>; 2],
}

pub trait MergeObserver {
    type Error: Into<Classified>;

    /// Judges a log that an integration brings in as the remote holds it.
    /// Refusing it leaves the local ref where it is.
    fn check(&mut self, _: &Snapshot<'_>, _: EntityType, _: &StoredLog) -> Result<(), Self::Error> {
        Ok(())
    }

    fn augment(&mut self, store: &Store, log: MergeLog<'_>) -> Result<Vec<Record>, Self::Error>;
}

impl MergeObserver for () {
    type Error = std::convert::Infallible;

    fn augment(&mut self, _: &Store, _: MergeLog<'_>) -> Result<Vec<Record>, Self::Error> {
        Ok(Vec::new())
    }
}

impl Locked<'_> {
    pub fn integrate(
        &self,
        tracking: ObjectId,
        merge: &mut impl MergeObserver,
        moved: &mut dyn RefObserver,
    ) -> Result<Integration<'_>, Error> {
        let local = self.store.tip()?;
        let backend = &self.store.backend;
        if local == tracking {
            return Ok(Integration::Unchanged);
        }
        shared::read_at(backend, local)?
            .check_store(shared::read_at(backend, tracking)?)
            .map_err(|_| Error::MergeConfig)?;
        let base = backend.merge_base(local, tracking)?;
        if base == Some(tracking) {
            return Ok(Integration::Unchanged);
        }
        if base == Some(local) {
            check_brought(self.store, Some(local), tracking, merge)?;
            return self
                .advance(local, tracking, moved)
                .map(Integration::FastForwarded);
        }
        let left = backend.commit(local)?.tree;
        let remote = self.store.snapshot_at(tracking)?;
        let edits = union(self.store, local, left, &remote, merge)?;
        Ok(Integration::Diverged(PendingMerge {
            locked: self,
            local,
            tracking,
            local_tree: left,
            edits,
        }))
    }

    fn advance(
        &self,
        old: ObjectId,
        new: ObjectId,
        moved: &mut dyn RefObserver,
    ) -> Result<Receipt, Error> {
        move_ref(
            &self.store.backend,
            &self.lock,
            Some(old),
            new,
            Movement::NeedsHistoryWalk,
            moved,
        )?;
        Ok(Receipt { old, new })
    }
}

/// Reads and judges each log that moving a ref from `old` to the commit `new`
/// brings, so that a ref never moves to a log that later commands can't read.
pub(crate) fn check_brought(
    store: &Store,
    old: Option<ObjectId>,
    new: ObjectId,
    observer: &mut impl MergeObserver,
) -> Result<(), Error> {
    let backend = &store.backend;
    let candidate = store.snapshot_at(new)?;
    let previous = old.map(|id| store.snapshot_at(id)).transpose()?;
    // A removed entity can invalidate a reference in a log that did not change.
    let base = previous
        .filter(|prior| candidate.contains_all_from(prior))
        .map(|prior| prior.root);
    for change in changed_logs(backend, base, candidate.root)? {
        let log = stored_log::read(backend, change.entity, change.new)?;
        judge(observer, &candidate, change.ty, &log)?;
    }
    Ok(())
}

fn judge(
    observer: &mut impl MergeObserver,
    candidate: &Snapshot<'_>,
    ty: EntityType,
    log: &StoredLog,
) -> Result<(), Error> {
    observer
        .check(candidate, ty, log)
        .map_err(|source| Error::BroughtLog {
            entity: log.entity,
            source: source.into(),
        })
}

fn union(
    store: &Store,
    local: ObjectId,
    left: ObjectId,
    remote: &Snapshot<'_>,
    merge: &mut impl MergeObserver,
) -> Result<TreeEdits, Error> {
    let backend = &store.backend;
    let mut edits = TreeEdits::new();
    for change in changed_logs(backend, Some(left), remote.root)? {
        let ty = change.ty;
        let path = entity_path(ty, change.entity);
        let path = || path.each_ref().map(String::as_bytes);
        let Some(old) = change.old else {
            let theirs = stored_log::read(backend, change.entity, change.new)?;
            judge(merge, remote, ty, &theirs)?;
            edits.descend(path())?.graft([], change.new)?;
            continue;
        };
        let mut reusable = stored_log::Reusable::default();
        let mut ours = reusable
            .read(backend, change.entity, old)?
            .records
            .into_vec();
        let brought = reusable.read(backend, change.entity, change.new)?;
        let our_ids: BTreeSet<_> = ours.iter().map(Record::id).collect();
        let their_ids: BTreeSet<_> = brought.records.iter().map(Record::id).collect();
        let their_additions: BTreeSet<_> = their_ids.difference(&our_ids).copied().collect();
        if their_additions.is_empty() {
            continue;
        }
        // Judged as the remote holds it, so that damage in it isn't reported
        // as a failure to combine.
        judge(merge, remote, ty, &brought)?;
        let our_additions: BTreeSet<_> = our_ids.difference(&their_ids).copied().collect();
        if our_additions.is_empty() {
            edits.descend(path())?.graft([], change.new)?;
            continue;
        }
        ours.extend(
            brought
                .records
                .into_iter()
                .filter(|record| their_additions.contains(&record.id())),
        );
        let appended = merge
            .augment(
                store,
                MergeLog {
                    entity_type: ty,
                    entity: change.entity,
                    tips: [local, remote.tip()],
                    records: &ours,
                    added: [&our_additions, &their_additions],
                },
            )
            .map_err(|source| Error::MergeObserver {
                entity: change.entity,
                source: source.into(),
            })?;
        ours.extend(appended);
        let united = Log::build(ours)?;
        let target = edits.descend(path())?;
        target.replace();
        stage(&reusable, target, united.entries())?;
    }
    Ok(edits)
}

fn stage(
    reusable: &stored_log::Reusable,
    target: &mut TreeEdits,
    entries: &[Entry],
) -> Result<(), Error> {
    for entry in entries {
        let name = entry.name().as_str().as_bytes();
        match (entry, reusable.find(entry)) {
            (Entry::Index { .. }, Some(id)) => target.graft([name], id)?,
            (Entry::Chunk { .. }, Some(id)) => target.blob_ref(name, id),
            (Entry::Index { entries, .. }, None) => {
                stage(reusable, target.descend([name])?, entries)?
            }
            (Entry::Chunk { bytes, .. }, None) => target.blob([name], bytes.clone())?,
        }
    }
    Ok(())
}
