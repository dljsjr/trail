use proptest::prelude::*;
use trail_id::{EntityId, OpId};
use trail_jcs::{Object, Value, canonicalize, canonicalize_object};
use trail_nonce::Nonce;
use trail_op::{CanonicalObject, EntityType, Form, OpKind, Operation, Record, Source};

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
        Just(OpKind::SetBody),
        Just(OpKind::AddRelation),
        Just(OpKind::RemoveRelation),
        Just(OpKind::Move),
        Just(OpKind::Conflict),
        Just(OpKind::Resolve),
    ]
}

fn source() -> impl Strategy<Value = Source> {
    prop_oneof![
        Just(Source::Command),
        Just(Source::ManualEdit),
        Just(Source::Merge),
        Just(Source::Import),
        "[a-z-]{1,12}".prop_filter_map("a known source", |name| {
            let known = matches!(
                name.as_str(),
                "command" | "manual_edit" | "merge" | "import"
            );
            (!known).then_some(Source::Other(name))
        }),
    ]
}

fn operation() -> impl Strategy<Value = Operation> {
    let placement = (entity_type(), kind(), source(), entity_id(), entity_id());
    let numbers = (1..(1u64 << 53), 0..(1u64 << 53));
    let sets = prop::collection::btree_set(op_id(), 0..4);
    let texts = (any::<String>(), prop::option::of(any::<String>()));
    (placement, numbers, sets, texts).prop_map(
        |(
            (entity_type, kind, source, entity, author),
            (lamport, ts),
            resolves,
            (payload, meta),
        )| {
            let merged = source == Source::Merge;
            let may_omit_author = entity_type == EntityType::Identity && kind == OpKind::Create;
            Operation {
                entity: (kind != OpKind::Create).then_some(entity),
                nonce: (!merged).then(Nonce::generate),
                author: (!merged && !may_omit_author).then_some(author),
                entity_type,
                kind,
                lamport,
                resolves: resolves.into_iter().collect(),
                ts,
                source,
                meta: meta.map(object_of),
                payload: object_of(payload),
            }
        },
    )
}

proptest! {
    #[test]
    fn encode_then_parse_gives_back_the_operation_and_the_same_bytes(operation in operation()) {
        let record = operation.encode().unwrap();

        prop_assert_eq!(record.form(), &Form::Understood(operation));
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
    fn unknown_members_survive_a_round_trip_byte_for_byte(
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

        let record = Record::parse(&bytes).unwrap();

        prop_assert!(matches!(record.form(), Form::NotUnderstood(_)));
        prop_assert_eq!(record.as_bytes(), bytes.as_slice());
        prop_assert_eq!(record.id(), OpId::of(&bytes));
        prop_assert_eq!(&record.entity_type(), &known.entity_type());
    }
}
