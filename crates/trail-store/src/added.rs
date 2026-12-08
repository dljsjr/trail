//! What a commit holds that another one doesn't, for walks over history.

use trail_backend_gix::Git;
use trail_id::EntityId;
use trail_object_id::ObjectId;
use trail_op::{EntityType, Record};

use crate::{Error, Store, snapshot::changed_logs, stored_log};

/// Reads commits and what their logs added, without changing the store.
pub struct HistoryReader<'a> {
    backend: &'a Git,
}

impl Store {
    /// Whether the repository holds a Git object of this ID, with the limits
    /// of [`trail_backend_gix::Git::has_object`].
    pub fn has_commit(&self, commit: ObjectId) -> Result<bool, Error> {
        Ok(self.backend.has_object(commit)?)
    }

    /// Reuses decoded Git objects for the duration of one history walk.
    pub fn with_cached_history<T>(&self, read: impl FnOnce(HistoryReader<'_>) -> T) -> T {
        self.backend
            .with_cached_history(|backend| read(HistoryReader { backend }))
    }
}

impl HistoryReader<'_> {
    pub fn parents(&self, commit: ObjectId) -> Result<Vec<ObjectId>, Error> {
        Ok(self.backend.commit(commit)?.parents)
    }

    /// The records that the logs of `new` hold and those of `old` don't, or
    /// every record of `new` without `old`, grouped by the new log's location.
    /// Only the trees and history parts that differ are read.
    pub fn added(
        &self,
        old: Option<ObjectId>,
        new: ObjectId,
    ) -> Result<Vec<(EntityType, EntityId, Vec<Record>)>, Error> {
        let tree = |id| {
            self.backend
                .commit(id)
                .map(|commit| commit.tree)
                .map_err(Error::from)
        };
        let old = old.map(tree).transpose()?;
        let mut records = Vec::new();
        for log in changed_logs(self.backend, old, tree(new)?)? {
            let added = stored_log::added(self.backend, &log)?;
            if !added.is_empty() {
                records.push((log.ty, log.entity, added));
            }
        }
        Ok(records)
    }
}
