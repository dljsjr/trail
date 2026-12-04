//! What a commit holds that another one doesn't, for walks over history
//! (storage spec 12.1).

use trail_object_id::ObjectId;
use trail_op::{EntityType, Record};

use crate::{Error, Store, snapshot::changed_logs, stored_log};

impl Store {
    pub fn parents(&self, commit: ObjectId) -> Result<Vec<ObjectId>, Error> {
        Ok(self.backend.commit(commit).map_err(Error::backend)?.parents)
    }

    /// The records that the logs of `new` hold and those of `old` don't, or
    /// every record of `new` without `old`. Only the trees and history parts
    /// that differ are read.
    pub fn added(
        &self,
        ty: EntityType,
        old: Option<ObjectId>,
        new: ObjectId,
    ) -> Result<Vec<Record>, Error> {
        let tree = |id| {
            self.backend
                .commit(id)
                .map(|commit| commit.tree)
                .map_err(Error::backend)
        };
        let old = old.map(tree).transpose()?;
        let mut records = Vec::new();
        for log in changed_logs(&self.backend, ty, old, tree(new)?)? {
            records.extend(stored_log::added(&self.backend, &log)?);
        }
        Ok(records)
    }
}
