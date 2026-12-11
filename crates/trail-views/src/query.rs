use std::convert::Infallible;

use trail_id::EntityId;
use trail_rules::{Query, RuleRow};

use crate::State;

impl Query for State {
    type Error = Infallible;

    fn row(&self, id: EntityId) -> Result<Option<RuleRow>, Self::Error> {
        Ok(self.task(id).map(|read| RuleRow {
            relations: read.entity.relations.clone(),
        }))
    }
}
