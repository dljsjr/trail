//! What a commit holds that another one doesn't, for walks over history
//! (storage spec 12.1).

use trail_id::EntityId;
use trail_object_id::ObjectId;
use trail_op::{EntityType, Record};

use crate::{Error, Store, snapshot::changed_logs, stored_log};

impl Store {
    /// Whether the repository holds a Git object of this ID, with the limits
    /// of [`trail_backend_gix::Git::has_object`].
    pub fn has_commit(&self, commit: ObjectId) -> Result<bool, Error> {
        Ok(self.backend.has_object(commit)?)
    }

    pub fn parents(&self, commit: ObjectId) -> Result<Vec<ObjectId>, Error> {
        Ok(self.backend.commit(commit)?.parents)
    }

    /// The records that the logs of `new` hold and those of `old` don't, or
    /// every record of `new` without `old`, grouped by the new log's location.
    /// Only the trees and history parts that differ are read.
    pub fn added(
        &self,
        ty: EntityType,
        old: Option<ObjectId>,
        new: ObjectId,
    ) -> Result<Vec<(EntityId, Vec<Record>)>, Error> {
        let tree = |id| {
            self.backend
                .commit(id)
                .map(|commit| commit.tree)
                .map_err(Error::from)
        };
        let old = old.map(tree).transpose()?;
        let mut records = Vec::new();
        for log in changed_logs(&self.backend, ty, old, tree(new)?)? {
            let added = stored_log::added(&self.backend, &log)?;
            if !added.is_empty() {
                records.push((log.entity, added));
            }
        }
        Ok(records)
    }
}
