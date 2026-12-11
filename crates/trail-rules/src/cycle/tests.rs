use std::collections::BTreeMap;

use trail_entity::Placement;
use trail_schema::UNASSIGNED;

use crate::RuleRow;

use super::*;

fn id(byte: u8) -> EntityId {
    EntityId::from_bytes([byte; 32])
}

struct Rows(BTreeMap<EntityId, Option<RuleRow>>);

impl Query for Rows {
    type Error = &'static str;

    fn row(&self, id: EntityId) -> Result<Option<RuleRow>, Self::Error> {
        self.0
            .get(&id)
            .map(|row| {
                row.as_ref().map(|row| RuleRow {
                    relations: row.relations.clone(),
                })
            })
            .ok_or("Queried a row outside the reachable path")
    }
}

#[test]
fn only_new_links_of_an_existing_task_probe_reachable_rows() {
    let schema = Schema::format_1();
    let relation = schema.dependency_relation();
    let changed = Task {
        id: id(1),
        placement: Placement {
            project: id(0),
            kind: schema.default_task_kind(false).clone(),
            parent: None,
        },
        title: "Task".parse().unwrap(),
        status: schema.initial_status().clone(),
        priority: schema.default_task_priority().clone(),
        resolution: None,
        assignee: UNASSIGNED,
        reporter: id(0),
        legacy_keys: None,
        body: String::new(),
        relations: [(relation.clone(), [id(2)].into())].into(),
        conflicts: Vec::new(),
        created_at: 0_u64.try_into().unwrap(),
        updated_at: 0_u64.try_into().unwrap(),
    };
    let peer = RuleRow {
        relations: [(relation.clone(), [id(1), id(3)].into())].into(),
    };
    let before = Rows(
        [
            (
                id(1),
                Some(RuleRow {
                    relations: BTreeMap::new(),
                }),
            ),
            (id(2), Some(peer)),
            (id(3), None),
        ]
        .into(),
    );
    assert_eq!(
        introduced_cycle(&schema, &before, &changed),
        Ok(Some((relation, id(2))))
    );

    let empty = Rows([(id(1), None)].into());
    assert_eq!(introduced_cycle(&schema, &empty, &changed), Ok(None));
}
