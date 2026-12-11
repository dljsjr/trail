use crate::{
    Refusal, introduced,
    test_task::{Known, id, row, task},
};

use super::*;

#[test]
fn only_new_links_of_an_existing_task_probe_reachable_rows() {
    let schema = Schema::format_1();
    let relation = schema.dependency_relation();
    let mut changed = task(&schema, 1, "NOT STARTED");
    let previous = row(changed.clone());
    changed.relations.insert(relation.clone(), [id(2)].into());
    let mut peer = row(task(&schema, 2, "NOT STARTED"));
    peer.relations
        .insert(relation.clone(), [id(1), id(3)].into());
    let before = Known {
        rows: [
            (id(0), None),
            (id(1), Some(previous)),
            (id(2), Some(peer)),
            (id(3), None),
        ]
        .into(),
        incoming: Vec::new(),
    };
    assert_eq!(
        introduced(&schema, &before, &before, &changed),
        Ok(Some(Refusal::Cycle {
            task: id(1),
            peer: id(2),
            relation: relation.clone()
        }))
    );

    let new_or_unchanged = |prior| Known {
        rows: [(id(0), None), (id(1), prior)].into(),
        incoming: Vec::new(),
    };
    assert_eq!(
        introduced(
            &schema,
            &new_or_unchanged(None),
            &new_or_unchanged(None),
            &changed
        ),
        Ok(None)
    );
    assert_eq!(
        introduced(
            &schema,
            &new_or_unchanged(Some(row(changed.clone()))),
            &new_or_unchanged(Some(row(changed.clone()))),
            &changed
        ),
        Ok(None)
    );
}
