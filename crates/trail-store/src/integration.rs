use std::{collections::BTreeSet, fmt};

use trail_backend_gix::{Commit, CommitMeta};
use trail_id::{EntityId, OpId};
use trail_layout::entity_path;
use trail_object_id::ObjectId;
use trail_op::{EntityType, Record};
use trail_prolly::{Entry, Log};
use trail_recovery::Classified;

use crate::{
    Error, Head, Locked, LogReads, Movement, Receipt, RefObserver, Snapshot, Store, StoredLog,
    move_ref, snapshot::ChangedLog, stored_log, tree_edits::TreeEdits,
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
        let tree = self.edits.write(backend, guard, self.local_tree)?;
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
    fn check(
        &mut self,
        candidate: &Snapshot<'_>,
        ty: EntityType,
        log: &StoredLog,
    ) -> Result<(), Self::Error>;

    fn augment(&mut self, store: &Store, log: MergeLog<'_>) -> Result<Vec<Record>, Self::Error>;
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
        let left = Head::read(backend, local)?;
        let right = Head::read(backend, tracking)?;
        left.config()
            .check_store(right.config())
            .map_err(|_| Error::MergeConfig)?;
        let base = backend.merge_base(local, tracking)?;
        if base == Some(tracking) {
            return Ok(Integration::Unchanged);
        }
        if base == Some(local) {
            let remote = right.snapshot()?;
            check_brought(&remote, Some(&left.snapshot()?), merge, None)?;
            return self
                .advance(local, tracking, moved)
                .map(Integration::FastForwarded);
        }
        let (remote, changes) = right.snapshot_and_changes_from(&left)?;
        let edits = union(self.store, &left, &remote, changes, merge)?;
        Ok(Integration::Diverged(PendingMerge {
            locked: self,
            local,
            tracking,
            local_tree: left.tree(),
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

/// Judges the logs the candidate brings before it can become the new tip.
pub(crate) fn check_brought(
    candidate: &Snapshot<'_>,
    previous: Option<&Snapshot<'_>>,
    observer: &mut impl MergeObserver,
    mut reads: Option<&mut LogReads>,
) -> Result<(), Error> {
    // A removed entity can invalidate a reference in a log that did not change.
    let base = previous.filter(|prior| candidate.contains_all_from(prior));
    for (ty, entity, tree) in candidate.locations() {
        if base.and_then(|prior| prior.log_id(ty, entity)) != Some(tree) {
            match &mut reads {
                Some(reads) => judge(
                    observer,
                    candidate,
                    ty,
                    reads.read(candidate.backend, entity, tree)?.as_ref(),
                )?,
                None => judge(
                    observer,
                    candidate,
                    ty,
                    &stored_log::read(candidate.backend, entity, tree)?,
                )?,
            }
        }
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
    left: &Head<'_>,
    remote: &Snapshot<'_>,
    changes: Vec<ChangedLog>,
    merge: &mut impl MergeObserver,
) -> Result<TreeEdits, Error> {
    let backend = &store.backend;
    let mut edits = TreeEdits::new();
    for change in changes {
        let ty = change.ty;
        let path = entity_path(ty, change.entity);
        let [kind, first, second, leaf] = path.components().map(str::as_bytes);
        let parents = [kind, first, second];
        let Some(old) = change.old else {
            let theirs = stored_log::read(backend, change.entity, change.new)?;
            judge(merge, remote, ty, &theirs)?;
            edits.descend(parents)?.keep_tree(leaf, change.new);
            continue;
        };
        let (local, local_parts) = stored_log::read_for_merge(backend, change.entity, old)?;
        let (brought, remote_parts) =
            stored_log::read_for_merge(backend, change.entity, change.new)?;
        let mut ours = local.records.into_vec();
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
            edits.descend(parents)?.keep_tree(leaf, change.new);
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
                    tips: [left.tip(), remote.tip()],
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
        let target = edits.descend(parents.into_iter().chain([leaf]))?;
        target.replace();
        stage([&local_parts, &remote_parts], target, united.into_entries())?;
    }
    Ok(edits)
}

fn stage(
    reusable: [&stored_log::ReusableParts; 2],
    target: &mut TreeEdits,
    entries: Vec<Entry>,
) -> Result<(), Error> {
    for entry in entries {
        let id = reusable.iter().find_map(|parts| parts.find(&entry));
        match (entry, id) {
            (Entry::Index { name, .. }, Some(id)) => target.keep_tree(name.as_str().as_bytes(), id),
            (Entry::Chunk { name, .. }, Some(id)) => target.keep_blob(name.as_str().as_bytes(), id),
            (Entry::Index { name, entries }, None) => {
                stage(
                    reusable,
                    target.descend([name.as_str().as_bytes()])?,
                    entries,
                )?;
            }
            (Entry::Chunk { name, bytes }, None) => target.blob(name.as_str().as_bytes(), bytes),
        }
    }
    Ok(())
}
