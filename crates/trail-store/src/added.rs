//! What a commit holds that another one doesn't, for walks over history.

use trail_backend_gix::{Commit, Objects};
use trail_id::EntityId;
use trail_object_id::ObjectId;
use trail_op::{EntityType, Record};

use crate::{Error, Store, snapshot::changed_logs, stored_log};

/// Reads commits and what their logs added, without changing the store.
pub struct HistoryReader<'a> {
    objects: &'a Objects<'a>,
}

pub struct HistoryCommit {
    pub tree: HistoryTree,
    pub parents: Vec<ObjectId>,
}

/// The root tree named by a decoded commit.
#[derive(Clone, Copy)]
pub struct HistoryTree(ObjectId);

impl Store {
    /// Reuses decoded Git objects for the duration of one history walk.
    pub fn with_cached_history<T>(&self, read: impl FnOnce(HistoryReader<'_>) -> T) -> T {
        self.backend
            .with_cached_history(|objects| read(HistoryReader { objects }))
    }
}

impl HistoryReader<'_> {
    pub fn commit(&self, id: ObjectId) -> Result<HistoryCommit, Error> {
        let Commit { tree, parents } = self.objects.commit(id)?;
        Ok(HistoryCommit {
            tree: HistoryTree(tree),
            parents,
        })
    }

    /// The records that the logs of `new` hold and those of `old` don't, or
    /// every record of `new` without `old`, grouped by the new log's location.
    /// Only the trees and history parts that differ are read.
    pub fn added(
        &self,
        old: Option<HistoryTree>,
        new: HistoryTree,
    ) -> Result<Vec<(EntityType, EntityId, Vec<Record>)>, Error> {
        let mut records = Vec::new();
        for log in changed_logs(self.objects, old.map(|tree| tree.0), new.0)? {
            let added = stored_log::added(self.objects, &log)?;
            if !added.is_empty() {
                records.push((log.ty, log.entity, added));
            }
        }
        Ok(records)
    }
}
