use std::{
    collections::{BTreeMap, btree_map::Entry},
    rc::Rc,
};

use trail_backend_gix::Git;
use trail_id::EntityId;
use trail_object_id::ObjectId;
use trail_op::EntityType;

use crate::{Error, Snapshot, StoredLog, stored_log};

/// Structurally checked histories retained only while one sync uses them.
#[derive(Default)]
pub struct LogReads {
    logs: BTreeMap<(EntityId, ObjectId), Rc<StoredLog>>,
}

impl LogReads {
    pub fn logs(
        &mut self,
        snapshot: &Snapshot<'_>,
        ty: EntityType,
    ) -> Result<Vec<Rc<StoredLog>>, Error> {
        snapshot
            .locations_of(ty)
            .map(|(entity, tree)| self.read(snapshot.backend, entity, tree))
            .collect()
    }

    pub fn take_logs(
        &mut self,
        snapshot: &Snapshot<'_>,
        ty: EntityType,
    ) -> Result<Vec<StoredLog>, Error> {
        snapshot
            .locations_of(ty)
            .map(|(entity, tree)| match self.logs.remove(&(entity, tree)) {
                Some(log) => Ok(Rc::unwrap_or_clone(log)),
                None => stored_log::read(snapshot.backend, entity, tree),
            })
            .collect()
    }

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
