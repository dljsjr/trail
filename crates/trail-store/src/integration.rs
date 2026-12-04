use std::{collections::BTreeSet, error::Error as StdError};

use trail_backend_gix::{Commit, CommitMeta};
use trail_id::{EntityId, OpId};
use trail_layout::{StoreRef, entity_path};
use trail_name_grammar::TypeName;
use trail_object_id::ObjectId;
use trail_op::{EntityType, Record};
use trail_prolly::{Entry, Log};

use crate::{
    Error, Locked, Movement, Receipt, RefObserver, Store, StoredLog, move_ref,
    snapshot::changed_logs, stored_log, tree_edits::TreeEdits,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Integration {
    Unchanged,
    Adopted(Receipt),
    FastForwarded(Receipt),
    Merged(Receipt),
}

pub struct MergeAuthor {
    pub name: String,
    pub email: String,
    pub seconds: i64,
}

pub struct MergeLog<'a> {
    pub ref_type: EntityType,
    pub entity_type: &'a TypeName,
    pub entity: EntityId,
    pub tips: [ObjectId; 2],
    pub records: &'a [Record],
    pub added: [&'a BTreeSet<OpId>; 2],
}

pub trait MergeObserver {
    type Error: Into<Box<dyn StdError + Send + Sync>>;

    /// Judges a log that an integration brings in as the remote holds it.
    /// Refusing it leaves the local ref where it is.
    fn check(&mut self, _: &StoredLog) -> Result<(), Self::Error> {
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
        ty: EntityType,
        tracking: Option<ObjectId>,
        author: impl FnOnce() -> Result<MergeAuthor, Box<dyn StdError + Send + Sync>>,
        merge: &mut impl MergeObserver,
        moved: &mut dyn RefObserver,
    ) -> Result<Integration, Error> {
        let Some(tracking) = tracking else {
            return Ok(Integration::Unchanged);
        };
        let name = StoreRef::Entity(ty);
        let local = self.store.tip(name)?;
        let backend = &self.store.backend;
        let mut finish = |new| {
            move_ref(
                backend,
                &self.lock,
                name,
                local,
                new,
                Movement::Moved,
                moved,
            )?;
            Ok(Receipt {
                name,
                old: local,
                new,
            })
        };
        let Some(local) = local else {
            check_brought(self.store, ty, None, tracking, merge)?;
            return finish(tracking).map(Integration::Adopted);
        };
        let base = backend.merge_base(local, tracking)?;
        if base == Some(tracking) {
            return Ok(Integration::Unchanged);
        }
        if base == Some(local) {
            check_brought(self.store, ty, Some(local), tracking, merge)?;
            return finish(tracking).map(Integration::FastForwarded);
        }
        let roots = |commit| {
            backend
                .commit(commit)
                .map(|commit| commit.tree)
                .map_err(Error::from)
        };
        let left = roots(local)?;
        let right = roots(tracking)?;
        let edits = union(self.store, ty, [local, tracking], [left, right], merge)?;
        let MergeAuthor {
            name: author_name,
            email,
            seconds,
        } = author().map_err(Error::MergeAuthor)?;
        let message = format!("Merge Trail data on {name}");
        let meta = CommitMeta {
            name: &author_name,
            email: &email,
            seconds,
            message: &message,
        };
        let tree = edits.write(backend, &self.lock.guard, Some(left))?;
        let new = backend.write_commit(
            &self.lock.guard,
            Commit {
                tree,
                parents: vec![local, tracking],
            },
            &meta,
        )?;
        finish(new).map(Integration::Merged)
    }
}

/// Reads and judges each log that moving a ref from `old` to the commit `new`
/// brings, so that a ref never moves to a log that later commands can't read.
fn check_brought(
    store: &Store,
    ty: EntityType,
    old: Option<ObjectId>,
    new: ObjectId,
    observer: &mut impl MergeObserver,
) -> Result<(), Error> {
    let backend = &store.backend;
    let tree = |id| backend.commit(id).map(|commit| commit.tree);
    let old = old.map(tree).transpose()?;
    for change in changed_logs(backend, ty, old, tree(new)?)? {
        let log = stored_log::read(backend, &change.entity_type, change.entity, change.new)?;
        judge(observer, &log)?;
    }
    Ok(())
}

fn judge(observer: &mut impl MergeObserver, log: &StoredLog) -> Result<(), Error> {
    observer.check(log).map_err(|source| Error::BroughtLog {
        entity: log.entity,
        source: source.into(),
    })
}

fn union(
    store: &Store,
    ty: EntityType,
    tips: [ObjectId; 2],
    [left, right]: [ObjectId; 2],
    merge: &mut impl MergeObserver,
) -> Result<TreeEdits, Error> {
    let backend = &store.backend;
    let mut edits = TreeEdits::new();
    for change in changed_logs(backend, ty, Some(left), right)? {
        let path = entity_path(&change.entity_type, change.entity);
        let path = || path.each_ref().map(String::as_bytes);
        let Some(old) = change.old else {
            let theirs = stored_log::read(backend, &change.entity_type, change.entity, change.new)?;
            judge(merge, &theirs)?;
            edits.descend(path()).graft([], change.new);
            continue;
        };
        let mut reusable = stored_log::Reusable::default();
        let mut ours = reusable
            .read(backend, &change.entity_type, change.entity, old)?
            .records;
        let brought = reusable.read(backend, &change.entity_type, change.entity, change.new)?;
        let our_ids: BTreeSet<_> = ours.iter().map(Record::id).collect();
        let their_ids: BTreeSet<_> = brought.records.iter().map(Record::id).collect();
        let their_additions: BTreeSet<_> = their_ids.difference(&our_ids).copied().collect();
        if their_additions.is_empty() {
            continue;
        }
        let our_additions: BTreeSet<_> = our_ids.difference(&their_ids).copied().collect();
        if our_additions.is_empty() {
            judge(merge, &brought)?;
            edits.descend(path()).graft([], change.new);
            continue;
        }
        ours.extend(
            brought
                .records
                .into_iter()
                .filter(|record| their_additions.contains(&record.id())),
        );
        ours.sort_unstable_by_key(|record| (record.lamport(), record.id()));
        let appended = merge
            .augment(
                store,
                MergeLog {
                    ref_type: ty,
                    entity_type: &change.entity_type,
                    entity: change.entity,
                    tips,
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
        let target = edits.descend(path());
        target.replace();
        stage(&reusable, target, united.entries());
    }
    Ok(edits)
}

fn stage(reusable: &stored_log::Reusable, target: &mut TreeEdits, entries: &[Entry]) {
    for entry in entries {
        let name = entry.name().as_str().as_bytes();
        match (entry, reusable.find(entry)) {
            (Entry::Index { .. }, Some(id)) => target.graft([name], id),
            (Entry::Chunk { .. }, Some(id)) => target.blob_ref(name, id),
            (Entry::Index { entries, .. }, None) => {
                stage(reusable, target.descend([name]), entries)
            }
            (Entry::Chunk { bytes, .. }, None) => target.blob([name], bytes.clone()),
        }
    }
}
