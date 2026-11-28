use trail_log::Log;

use crate::support::{create, entity_of, set_body, type_name};

#[test]
fn the_log_orders_by_lamport_time_then_by_id_whatever_the_input_order() {
    let create = create();
    let entity = entity_of(&create);
    let mut same_time = [set_body(entity, 2, "a"), set_body(entity, 2, "b")];
    same_time.sort_by_key(|record| record.id());
    let later = set_body(entity, 3, "c");

    let log = Log::new(
        &type_name("task"),
        [
            later.clone(),
            same_time[1].clone(),
            create.clone(),
            same_time[0].clone(),
        ],
    )
    .unwrap();

    let ids: Vec<_> = log.entries().iter().map(|e| e.record().id()).collect();
    assert_eq!(
        ids,
        [
            create.id(),
            same_time[0].id(),
            same_time[1].id(),
            later.id()
        ]
    );
    assert_eq!(log.entity(), entity);
    assert_eq!(log.entity_type().as_str(), "task");
}

#[test]
fn the_next_lamport_time_is_one_more_than_the_highest_in_the_log() {
    let create = create();
    let entity = entity_of(&create);
    let log = Log::new(&type_name("task"), [create.clone()]).unwrap();
    assert_eq!(log.next_lamport(), 2);

    let log = Log::new(
        &type_name("task"),
        [set_body(entity, 7, "a"), create, set_body(entity, 4, "b")],
    )
    .unwrap();
    assert_eq!(log.next_lamport(), 8);
}
