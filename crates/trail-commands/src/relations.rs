use std::collections::BTreeSet;

use trail_entity::Task;
use trail_keys::{DisplayKeys, TaskRef};
use trail_payload::{Assignment, Relation};
use trail_schema::Schema;
use trail_views::State;

use crate::Error;

/// Replace each supplied set; leave omitted sets untouched.
#[derive(Debug, Default)]
pub struct TaskRelations {
    pub blocked_by: Option<Vec<TaskRef>>,
    pub depends_on: Option<Vec<TaskRef>>,
    pub related: Option<Vec<TaskRef>>,
}

impl TaskRelations {
    pub(crate) fn plan(
        self,
        state: &State,
        schema: &Schema,
        previous: Option<&Task>,
    ) -> Result<Option<Vec<Assignment>>, Error> {
        let wanted = [
            (schema.blocker_relation(), self.blocked_by),
            (schema.dependency_relation(), self.depends_on),
            (schema.related_relation(), self.related),
        ];
        if wanted.iter().all(|(_, peers)| peers.is_none()) {
            return Ok(None);
        }
        let entries = state.key_entries()?;
        let keys = DisplayKeys::new(&entries);
        let mut assignments = Vec::new();
        let empty = BTreeSet::new();
        for (relation, references) in wanted {
            let Some(references) = references else {
                continue;
            };
            let mut peers = BTreeSet::new();
            for reference in references {
                let peer = keys.resolve_task(&reference)?;
                if !peers.insert(peer) {
                    let key = keys
                        .display_keys()
                        .remove(&peer)
                        .ok_or(Error::Unlisted(peer))?;
                    return Err(Error::RepeatedRelationPeer {
                        relation: relation.clone(),
                        key,
                    });
                }
            }
            let current = previous
                .and_then(|task| task.relations.get(relation))
                .unwrap_or(&empty);
            for (present, ids) in [
                (false, current.difference(&peers)),
                (true, peers.difference(current)),
            ] {
                assignments.extend(ids.map(|&peer| Assignment::Relation {
                    relation: Relation {
                        relation: relation.clone(),
                        peer,
                    },
                    present,
                }));
            }
        }
        Ok(Some(assignments))
    }
}
