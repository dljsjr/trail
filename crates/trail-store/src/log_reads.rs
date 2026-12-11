use std::{
    collections::{BTreeMap, btree_map::Entry},
    rc::Rc,
};

use trail_backend_gix::Git;
use trail_id::EntityId;
use trail_object_id::ObjectId;

use crate::{Error, StoredLog, stored_log};

/// Structurally checked histories retained only while one sync uses them.
#[derive(Default)]
pub struct LogReads {
    logs: BTreeMap<(EntityId, ObjectId), Rc<StoredLog>>,
}

impl LogReads {
    pub(crate) fn read(
        &mut self,
        backend: &Git,
        entity: EntityId,
        tree: ObjectId,
    ) -> Result<Rc<StoredLog>, Error> {
        let log = match self.logs.entry((entity, tree)) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(Rc::new(stored_log::read(backend, entity, tree)?)),
        };
        Ok(Rc::clone(log))
    }
}
