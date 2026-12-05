use proptest::prelude::*;
use trail_id::{EntityId, OpId};
use trail_jcs::{Object, Value, canonicalize, canonicalize_object};
use trail_nonce::Nonce;
use trail_op::{
    Author, CanonicalObject, EntityType, Error, OpKind, Operation, OperationData, Origin, Record,
    Source, Subject,
};

fn op_id() -> impl Strategy<Value = OpId> {
    any::<Vec<u8>>().prop_map(|bytes| OpId::of(&bytes))
}

fn entity_id() -> impl Strategy<Value = EntityId> {
    op_id().prop_map(EntityId::from)
}

fn object_of(text: String) -> CanonicalObject {
    let object = Object::new([("k".to_owned(), Value::String(text))]).unwrap();
    CanonicalObject::from_bytes(&canonicalize_object(&object).unwrap()).unwrap()
}

fn entity_type() -> impl Strategy<Value = EntityType> {
    prop_oneof![
        Just(EntityType::Task),
        Just(EntityType::Project),
        Just(EntityType::Identity)
    ]
}

fn kind() -> impl Strategy<Value = OpKind> {
    prop_oneof![
        Just(OpKind::Create),
        Just(OpKind::SetField),
        Just(OpKind::UnsetField),
        Just(OpKind::SetBody),
        Just(OpKind::AddRelation),
        Just(OpKind::RemoveRelation),
        Just(OpKind::Conflict),
        Just(OpKind::Resolve),
    ]
}

fn source() -> impl Strategy<Value = Source> {
    prop_oneof![
        Just(Source::Command),
        Just(Source::ManualEdit),
        Just(Source::Merge),
    ]
}

fn operation() -> impl Strategy<Value = Operation> {
    let placement = (entity_type(), kind(), source(), entity_id(), entity_id());
    let numbers = (1..(1u64 << 53), 0..=trail_op::Timestamp::MAX_MILLIS);
    let sets = prop::collection::btree_set(op_id(), 0..4);
    let text = any::<String>();
    (placement, numbers, sets, text).prop_map(
        |((entity_type, kind, source, entity, author), (lamport, ts), resolves, payload)| {
            let subject = if kind == OpKind::Create {
                Subject::Create
            } else {
                Subject::Change(entity)
            };
            let author = if entity_type == EntityType::Identity && subject == Subject::Create {
                Author::ThisIdentity
            } else {
                Author::Identity(author)
            };
            let nonce = Nonce::generate().unwrap();
            let origin = match source {
                Source::Command => Origin::Command { nonce, author },
                Source::ManualEdit => Origin::ManualEdit { nonce, author },
                Source::Merge => Origin::Merge,
                Source::Import => unreachable!("the strategy generates ordinary changes"),
            };
            Operation::new(
                entity_type,
                kind,
                subject,
                origin,
                OperationData {
                    lamport: lamport.try_into().unwrap(),
                    ts: ts.try_into().unwrap(),
                    resolves,
                    payload: object_of(payload),
                },
            )
            .unwrap()
        },
    )
}

proptest! {
    #[test]
    fn encode_then_parse_gives_back_the_operation_and_the_same_bytes(operation in operation()) {
        let record = operation.encode().unwrap();

        prop_assert_eq!(record.operation(), &operation);
        let parsed = Record::parse(record.as_bytes()).unwrap();
        prop_assert_eq!(parsed.as_bytes(), record.as_bytes());
        prop_assert_eq!(&parsed, &record);
    }

    #[test]
    fn the_id_is_the_hash_of_the_stored_bytes(operation in operation()) {
        let record = operation.encode().unwrap();

        prop_assert_eq!(record.id(), OpId::of(record.as_bytes()));
        prop_assert_eq!(operation.encode().unwrap().id(), record.id());
    }

    #[test]
    fn unknown_members_at_a_supported_version_are_corrupt(
        operation in operation(),
        extra in prop::collection::btree_map("[a-z]{1,8}", any::<String>(), 1..4),
    ) {
        let known = operation.encode().unwrap();
        let Value::Object(object) = trail_jcs::parse(known.as_bytes()).unwrap() else {
            unreachable!("a record is an object")
        };
        let mut members: Vec<(String, Value)> = object
            .iter()
            .map(|(name, value)| (name.to_owned(), value.clone()))
            .collect();
        members.extend(
            extra
                .into_iter()
                .filter(|(name, _)| object.get(name).is_none())
                .map(|(name, text)| (name, Value::String(text))),
        );
        prop_assume!(members.len() > object.iter().count());
        let bytes = canonicalize(&Value::Object(Object::new(members).unwrap())).unwrap();

        let error = Record::parse(&bytes).unwrap_err();

        prop_assert!(matches!(error, Error::Json(trail_jcs::Error::Decode(_))));
    }
}
