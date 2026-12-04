use trail_log::Log;
use trail_op::EntityType;

use crate::support::{create, entity_of, set_body};

#[test]
fn the_log_orders_by_lamport_time_then_by_id_whatever_the_input_order() {
    let create = create();
    let entity = entity_of(&create);
    let mut same_time = [set_body(entity, 2, "a"), set_body(entity, 2, "b")];
    same_time.sort_by_key(|record| record.id());
    let later = set_body(entity, 3, "c");

    let log = Log::new(
        EntityType::Task,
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
