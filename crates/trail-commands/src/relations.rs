use trail_keys::{DisplayKeys, TaskRef};
use trail_payload::{Assignment, Relation};
use trail_schema::Schema;
use trail_views::State;

use crate::Error;

#[derive(Debug, Default)]
pub struct TaskRelations {
    pub blocked_by: Option<Vec<TaskRef>>,
    pub depends_on: Option<Vec<TaskRef>>,
    pub related: Option<Vec<TaskRef>>,
}

impl TaskRelations {
    pub(crate) fn additions(
        self,
        state: &State,
        schema: &Schema,
    ) -> Result<Vec<Assignment>, Error> {
        let wanted = [
            (schema.blocker_relation(), self.blocked_by),
            (schema.dependency_relation(), self.depends_on),
            (schema.related_relation(), self.related),
        ];
        if wanted.iter().all(|(_, peers)| peers.is_none()) {
            return Ok(Vec::new());
        }
        let entries = state.key_entries()?;
        let keys = DisplayKeys::new(&entries);
        let mut assignments = Vec::new();
        for (relation, peers) in wanted {
            for reference in peers.into_iter().flatten() {
                assignments.push(Assignment::Relation {
                    relation: Relation {
                        relation: relation.clone(),
                        peer: keys.resolve_task(&reference)?,
                    },
                    present: true,
                });
            }
        }
        Ok(assignments)
    }
}
