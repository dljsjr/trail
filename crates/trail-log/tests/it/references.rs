use trail_id::OpId;
use trail_log::{Error, Log};
use trail_op::OpKind;

use crate::support::{
    concurrent_conflict, create, encode, entity_of, id, operation, set_body, type_name, with_v2,
};

#[test]
fn an_operation_may_resolve_a_conflict_of_the_log() {
    let create = create();
    let entity = entity_of(&create);
    let conflict = concurrent_conflict(entity, 2, create.id(), create.id());
    let mut resolver = operation(OpKind::SetBody, Some(entity), 3, r#"{"body":"x"}"#);
    resolver.resolves = vec![conflict.id()];

    assert!(Log::new(&type_name("task"), [create, conflict, encode(&resolver)]).is_ok());
}

#[test]
fn an_operation_that_resolves_something_that_is_not_a_conflict_is_rejected() {
    let create = create();
    let entity = entity_of(&create);
    let body = set_body(entity, 2, "a");
    for resolved in [body.id(), id(7).parse::<OpId>().unwrap()] {
        let mut resolver = operation(OpKind::SetBody, Some(entity), 3, r#"{"body":"x"}"#);
        resolver.resolves = vec![resolved];
        let resolver = encode(&resolver);
        assert_eq!(
            Log::new(
                &type_name("task"),
                [create.clone(), body.clone(), resolver.clone()]
            ),
            Err(Error::ResolvesNoConflict {
                operation: resolver.id(),
                resolved
            })
        );
    }
}

#[test]
fn a_conflict_that_the_reader_does_not_understand_can_still_be_resolved() {
    let create = create();
    let entity = entity_of(&create);
    let conflict = with_v2(&concurrent_conflict(entity, 2, create.id(), create.id()));
    let mut resolver = operation(OpKind::SetBody, Some(entity), 3, r#"{"body":"x"}"#);
    resolver.resolves = vec![conflict.id()];

    assert!(Log::new(&type_name("task"), [create, conflict, encode(&resolver)]).is_ok());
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
            Log::new(&type_name("task"), [create.clone(), conflict.clone()]),
            Err(Error::NamesUnknownOperation {
                conflict: conflict.id(),
                named
            })
        );
    }
}
