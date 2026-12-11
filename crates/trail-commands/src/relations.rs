use std::collections::BTreeSet;

use trail_cache::TaskRow;
use trail_keys::TaskRef;
use trail_payload::{Assignment, Relation};
use trail_schema::Schema;
use trail_views::PinnedBoard;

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
        &self,
        board: &PinnedBoard<'_>,
        schema: &Schema,
        previous: Option<&TaskRow>,
    ) -> Result<Option<Vec<Assignment>>, Error> {
        let wanted = [
            (schema.blocker_relation(), &self.blocked_by),
            (schema.dependency_relation(), &self.depends_on),
            (schema.related_relation(), &self.related),
        ];
        if wanted.iter().all(|(_, peers)| peers.is_none()) {
            return Ok(None);
        }
        let mut assignments = Vec::new();
        let empty = BTreeSet::new();
        for (relation, references) in wanted {
            let Some(references) = references else {
                continue;
            };
            let mut peers = BTreeSet::new();
            for reference in references {
                let peer = board.resolve_task(reference)?;
                if !peers.insert(peer) {
                    let row = board.require_task(peer)?;
                    return Err(Error::RepeatedRelationPeer {
                        relation: relation.clone(),
                        key: board.display_key_for(peer, row.placement.project)?,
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
