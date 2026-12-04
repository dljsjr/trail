use std::{collections::BTreeSet, error::Error as StdError};

use trail_backend::{Commit, CommitMeta};
use trail_backend_gix::Git;
use trail_id::{EntityId, OpId};
use trail_layout::{StoreRef, entity_path};
use trail_name_grammar::TypeName;
use trail_object_id::ObjectId;
use trail_op::{EntityType, Record};
use trail_prolly::{Entry, Log};

use crate::{
    Error, Locked, Movement, Receipt, RefObserver, Store, move_ref, snapshot::changed_logs,
    stored_log, tree_edits::TreeEdits,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Integration<I> {
    Unchanged,
    Adopted(Receipt<I>),
    FastForwarded(Receipt<I>),
    Merged(Receipt<I>),
}

pub struct MergeAuthor {
    pub name: String,
    pub email: String,
    pub seconds: i64,
}

pub struct MergeLog<'a, I> {
    pub ref_type: EntityType,
    pub entity_type: &'a TypeName,
    pub entity: EntityId,
    pub tips: [I; 2],
    pub records: &'a [Record],
    pub added: [&'a BTreeSet<OpId>; 2],
}

pub trait MergeObserver {
    type Error: Into<Box<dyn StdError + Send + Sync>>;

    fn augment(
        &mut self,
        store: &Store,
        log: MergeLog<'_, ObjectId>,
    ) -> Result<Vec<Record>, Self::Error>;
}

impl MergeObserver for () {
    type Error = std::convert::Infallible;

    fn augment(
        &mut self,
        _: &Store,
        _: MergeLog<'_, ObjectId>,
    ) -> Result<Vec<Record>, Self::Error> {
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
        moved: &mut dyn RefObserver<ObjectId>,
    ) -> Result<Integration<ObjectId>, Error> {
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
            backend.commit(tracking).map_err(Error::backend)?;
            return finish(tracking).map(Integration::Adopted);
        };
        if backend
            .is_ancestor(tracking, local)
            .map_err(Error::backend)?
        {
            return Ok(Integration::Unchanged);
        }
        if backend
            .is_ancestor(local, tracking)
            .map_err(Error::backend)?
        {
            return finish(tracking).map(Integration::FastForwarded);
        }
        let roots = |commit| {
            backend
                .commit(commit)
                .map(|commit| commit.tree)
                .map_err(Error::backend)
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
        let new = backend
            .write_commit(
                &self.lock.guard,
                Commit {
                    tree,
                    parents: vec![local, tracking],
                },
                &meta,
            )
            .map_err(Error::backend)?;
        finish(new).map(Integration::Merged)
    }
}

fn union(
    store: &Store,
    ty: EntityType,
    tips: [ObjectId; 2],
    [left, right]: [ObjectId; 2],
    merge: &mut impl MergeObserver,
) -> Result<TreeEdits<ObjectId>, Error> {
    let backend = &store.backend;
    let mut edits = TreeEdits::new();
    for change in changed_logs(backend, ty, Some(left), right)? {
        let path = entity_path(&change.entity_type, change.entity);
        let path = || path.each_ref().map(String::as_bytes);
        let Some(old) = change.old else {
            edits.descend(path()).graft([], change.new);
            continue;
        };
        let mut ours = stored_log::read(backend, &change.entity_type, change.entity, old)?.records;
        let theirs =
            stored_log::read(backend, &change.entity_type, change.entity, change.new)?.records;
        let our_ids: BTreeSet<_> = ours.iter().map(Record::id).collect();
        let their_ids: BTreeSet<_> = theirs.iter().map(Record::id).collect();
        let their_additions: BTreeSet<_> = their_ids.difference(&our_ids).copied().collect();
        if their_additions.is_empty() {
            continue;
        }
        let our_additions: BTreeSet<_> = our_ids.difference(&their_ids).copied().collect();
        if our_additions.is_empty() {
            edits.descend(path()).graft([], change.new);
            continue;
        }
        ours.extend(
            theirs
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
        let reusable = stored_log::Reusable::from_logs(backend, [old, change.new])?;
        stage(backend, &reusable, target, united.entries())?;
    }
    Ok(edits)
}

fn stage(
    backend: &Git,
    reusable: &stored_log::Reusable<ObjectId>,
    target: &mut TreeEdits<ObjectId>,
    entries: &[Entry],
) -> Result<(), Error> {
    for entry in entries {
        let name = entry.name().as_str().as_bytes();
        let existing = reusable.find(backend, entry)?;
        match (entry, existing) {
            (Entry::Index { .. }, Some(id)) => target.graft([name], id),
            (Entry::Chunk { .. }, Some(id)) => target.blob_ref(name, id),
            (Entry::Index { entries, .. }, None) => {
                stage(backend, reusable, target.descend([name]), entries)?
            }
            (Entry::Chunk { bytes, .. }, None) => target.blob([name], bytes.clone()),
        }
    }
    Ok(())
}
