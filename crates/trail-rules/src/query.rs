use std::collections::{BTreeMap, BTreeSet};

use trail_id::EntityId;
use trail_payload::RelationType;

/// The task state needed by rules, without its text or log.
#[derive(Clone)]
pub struct RuleRow {
    pub relations: BTreeMap<RelationType, BTreeSet<EntityId>>,
}

pub trait Query {
    type Error;

    fn row(&self, id: EntityId) -> Result<Option<RuleRow>, Self::Error>;
}
