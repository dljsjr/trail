use std::{
    collections::{BTreeMap, btree_map::Entry},
    rc::Rc,
};

use trail_backend_gix::Git;
use trail_id::EntityId;
use trail_object_id::ObjectId;
use trail_op::EntityType;

use crate::{
    Error, Snapshot, StoredLog,
    stored_log::{self, ReusableParts},
};

/// Structurally checked histories retained only while one sync uses them.
#[derive(Default)]
pub struct LogReads {
    logs: BTreeMap<(EntityId, ObjectId), Rc<LogRead>>,
}

pub struct LogRead {
    log: StoredLog,
    pub(crate) parts: ReusableParts,
}

impl LogRead {
    pub fn stored(&self) -> &StoredLog {
        &self.log
    }
}

impl LogReads {
    pub fn logs(
        &mut self,
        snapshot: &Snapshot<'_>,
        ty: EntityType,
    ) -> Result<Vec<Rc<LogRead>>, Error> {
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
                Some(read) => Ok(match Rc::try_unwrap(read) {
                    Ok(read) => read.log,
                    Err(read) => read.log.clone(),
                }),
                None => stored_log::read(snapshot.backend, entity, tree),
            })
            .collect()
    }

    pub(crate) fn read(
        &mut self,
        backend: &Git,
        entity: EntityId,
        tree: ObjectId,
    ) -> Result<Rc<LogRead>, Error> {
        let read = match self.logs.entry((entity, tree)) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let (log, parts) = stored_log::read_for_merge(backend, entity, tree)?;
                entry.insert(Rc::new(LogRead { log, parts }))
            }
        };
        Ok(Rc::clone(read))
    }
}
