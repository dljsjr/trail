use trail_id::OpId;
use trail_log::{Error, Log};
use trail_op::{EntityType, OpKind};

use crate::support::{
    concurrent_conflict, create, encode, entity_of, id, operation, resolving, set_body,
};

#[test]
fn an_operation_may_resolve_a_conflict_of_the_log() {
    let create = create();
    let entity = entity_of(&create);
    let left = set_body(entity, 2, "left");
    let right = set_body(entity, 2, "right");
    let conflict = observation(entity, &[left.id(), right.id()], create.id());
    let resolver = resolving(
        operation(OpKind::SetBody, Some(entity), 7, r#"{"body":"x"}"#),
        [conflict.id()],
    );

    assert!(
        Log::new(
            EntityType::Task,
            [create, left, right, conflict, encode(&resolver)]
        )
        .is_ok()
    );
}

#[test]
fn an_open_conflict_carries_the_entries_it_observed_in_that_log() {
    let create = create();
    let entity = entity_of(&create);
    let left = set_body(entity, 2, "left");
    let right = set_body(entity, 3, "right");
    let mut parents = [left.id(), right.id()];
    parents.sort();
    let base = create.id();
    let conflict = observation(entity, &parents, base);
    let observation = conflict.id();
    let log = Log::new(EntityType::Task, [right, conflict, left, create]).unwrap();
    let mut open = log.open_conflicts();
    let conflict = open.next().unwrap();

    assert_eq!(conflict.base().record().id(), base);
    assert_eq!(conflict.entry().record().id(), observation);
    assert_eq!(conflict.display.id, observation);
    assert!(
        conflict
            .parents()
            .map(|entry| entry.record().id())
            .eq(parents)
    );
    assert!(open.next().is_none());
}

#[test]
fn an_operation_that_resolves_something_that_is_not_a_conflict_is_rejected() {
    let create = create();
    let entity = entity_of(&create);
    let body = set_body(entity, 2, "a");
    for resolved in [body.id(), id(7).parse::<OpId>().unwrap()] {
        let resolver = resolving(
            operation(OpKind::SetBody, Some(entity), 3, r#"{"body":"x"}"#),
            [resolved],
        );
        let resolver = encode(&resolver);
        assert_eq!(
            Log::new(
                EntityType::Task,
                [create.clone(), body.clone(), resolver.clone()]
            ),
            Err(Error::ResolvesNoConflict {
                operation: resolver.id(),
                resolved
            })
        );
    }
}

fn observation(entity: trail_id::EntityId, parents: &[OpId], base: OpId) -> trail_op::Record {
    let mut parents = parents.to_vec();
    parents.sort();
    let parents = parents
        .iter()
        .map(|id| format!("\"{id}\""))
        .collect::<Vec<_>>()
        .join(",");
    encode(&operation(
        OpKind::Conflict,
        Some(entity),
        6,
        &format!(
            r#"{{"kind":"concurrent","parents":[{parents}],"targets":[{{"entity":"{entity}","part":"body"}}],"metadata":{{"base":"{base}"}}}}"#
        ),
    ))
}

#[test]
fn a_conflict_is_corrupt_if_its_parent_or_base_does_not_set_its_part() {
    let create = create();
    let entity = entity_of(&create);
    let left = set_body(entity, 2, "left");
    let right = set_body(entity, 2, "right");
    let unrelated = encode(&operation(
        OpKind::SetField,
        Some(entity),
        3,
        r#"{"field":"title","value":"Different"}"#,
    ));
    for (parents, base) in [
        ([left.id(), right.id()], unrelated.id()),
        ([left.id(), unrelated.id()], create.id()),
    ] {
        let conflict = observation(entity, &parents, base);
        assert!(
            Log::new(
                EntityType::Task,
                [
                    create.clone(),
                    left.clone(),
                    right.clone(),
                    unrelated.clone(),
                    conflict
                ]
            )
            .is_err()
        );
    }
}

#[test]
fn a_conflict_needs_at_least_two_distinct_values_different_from_its_base() {
    let create = create();
    let entity = entity_of(&create);
    let left = set_body(entity, 2, "left");
    let again = set_body(entity, 3, "left");
    let empty = set_body(entity, 2, "");
    for parents in [[left.id(), again.id()], [left.id(), empty.id()]] {
        let conflict = observation(entity, &parents, create.id());
        assert!(
            Log::new(
                EntityType::Task,
                [
                    create.clone(),
                    left.clone(),
                    again.clone(),
                    empty.clone(),
                    conflict
                ]
            )
            .is_err()
        );
    }
}

#[test]
fn the_parents_and_base_of_a_concurrent_conflict_are_operations_of_the_log() {
    let create = create();
    let entity = entity_of(&create);
    let stranger: OpId = id(7).parse().unwrap();
    for (parent, base, named) in [
        (stranger, create.id(), stranger),
        (create.id(), stranger, stranger),
    ] {
        let conflict = concurrent_conflict(entity, 2, parent, base);
        assert_eq!(
            Log::new(EntityType::Task, [create.clone(), conflict.clone()]),
            Err(Error::NamesUnknownOperation {
                conflict: conflict.id(),
                named
            })
        );
    }
}

#[test]
fn an_append_can_close_an_observation_from_the_checked_prefix() {
    let create = create();
    let entity = entity_of(&create);
    let left = set_body(entity, 2, "left");
    let right = set_body(entity, 2, "right");
    let conflict = observation(entity, &[left.id(), right.id()], create.id());
    let resolver = encode(&resolving(
        operation(OpKind::SetBody, Some(entity), 7, r#"{"body":"chosen"}"#),
        [conflict.id()],
    ));
    let records = [create, left, right, conflict];
    let before = Log::new(EntityType::Task, records.clone()).unwrap();

    let after = before
        .appended(trail_op::OrderedRecords::new([resolver.clone()]).unwrap())
        .unwrap();

    assert_eq!(before.open_conflicts().len(), 1);
    assert_eq!(after.open_conflicts().len(), 0);
    assert_eq!(
        after,
        Log::new(EntityType::Task, records.into_iter().chain([resolver])).unwrap()
    );
}

#[test]
fn an_append_still_rejects_a_nonconflict_resolution_target() {
    let create = create();
    let entity = entity_of(&create);
    let body = set_body(entity, 2, "earlier");
    let resolver = encode(&resolving(
        operation(OpKind::SetBody, Some(entity), 3, r#"{"body":"chosen"}"#),
        [body.id()],
    ));
    let before = Log::new(EntityType::Task, [create, body.clone()]).unwrap();
    let added = trail_op::OrderedRecords::new([resolver.clone()]).unwrap();

    assert_eq!(
        before.appended(added),
        Err(Error::ResolvesNoConflict {
            operation: resolver.id(),
            resolved: body.id(),
        })
    );
}

#[test]
fn an_append_cannot_move_the_checked_entry_positions() {
    let create = create();
    let entity = entity_of(&create);
    let last = set_body(entity, 4, "latest");
    let earlier = set_body(entity, 2, "earlier");
    let before = Log::new(EntityType::Task, [create, last]).unwrap();
    let added = trail_op::OrderedRecords::new([earlier.clone()]).unwrap();

    assert_eq!(
        before.appended(added),
        Err(Error::NotAfterLog(earlier.id()))
    );
}
