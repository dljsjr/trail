use hegel::{Generator, PrintableGenerator, TestCase, generators as gs};
use trail_id::{EntityId, OpId};
use trail_jcs::{Object, Value, canonicalize, canonicalize_object};
use trail_op::{
    Author, CanonicalObject, EntityType, Error, OpKind, Operation, OperationData, Origin, Record,
    Subject,
};

fn op_id() -> impl PrintableGenerator<OpId> {
    gs::binary().max_size(99).map(|bytes| OpId::of(&bytes))
}

fn text() -> impl PrintableGenerator<String> {
    gs::text().exclude_categories(&["C"]).max_size(32)
}

fn object_of(text: String) -> CanonicalObject {
    let object = Object::new([("k".to_owned(), Value::String(text))]).unwrap();
    CanonicalObject::from_bytes(&canonicalize_object(&object).unwrap()).unwrap()
}

#[hegel::composite]
fn operation(tc: &TestCase) -> Operation {
    let entity_type = tc.draw(gs::sampled_from(
        &[EntityType::Task, EntityType::Project, EntityType::Identity][..],
    ));
    let kind = tc.draw(gs::sampled_from(
        &[
            OpKind::Create,
            OpKind::SetField,
            OpKind::UnsetField,
            OpKind::SetBody,
            OpKind::AddRelation,
            OpKind::RemoveRelation,
            OpKind::Conflict,
            OpKind::Resolve,
        ][..],
    ));
    let subject = if kind == OpKind::Create {
        Subject::Create
    } else {
        Subject::Change(EntityId::from(tc.draw(op_id())))
    };
    let author = if entity_type == EntityType::Identity && subject == Subject::Create {
        Author::ThisIdentity
    } else {
        Author::Identity(EntityId::from(tc.draw(op_id())))
    };
    let nonce: [u8; 16] = tc.draw(gs::arrays(gs::integers::<u8>()));
    let nonce = trail_base32::encode(&nonce).parse().unwrap();
    let origin = if kind == OpKind::Resolve {
        Origin::Merge
    } else {
        tc.draw(gs::sampled_from(vec![
            Origin::Command { nonce, author },
            Origin::ManualEdit { nonce, author },
            Origin::Merge,
        ]))
    };
    let lamport = tc.draw(gs::integers::<u64>().min_value(1).max_value((1 << 53) - 1));
    let ts = tc.draw(gs::integers::<u64>().max_value(trail_op::Timestamp::MAX_MILLIS));
    let resolves = tc.draw(gs::btree_sets(op_id()).max_size(3));
    let payload = object_of(tc.draw(text()));
    Operation::new(
        entity_type,
        kind,
        subject,
        origin,
        OperationData {
            lamport: lamport.try_into().unwrap(),
            ts: ts.try_into().unwrap(),
            resolves,
            payload,
        },
    )
    .unwrap()
}

#[hegel::test]
fn encode_then_parse_gives_back_the_operation_and_the_same_bytes(tc: TestCase) {
    let operation = tc.draw(operation());
    let record = operation.clone().encode().unwrap();

    assert_eq!(record.operation(), &operation);
    let parsed = Record::parse(record.as_bytes()).unwrap();
    assert_eq!(parsed.as_bytes(), record.as_bytes());
    assert_eq!(&parsed, &record);
}

#[hegel::test]
fn the_id_is_the_hash_of_the_stored_bytes(tc: TestCase) {
    let operation = tc.draw(operation());
    let record = operation.clone().encode().unwrap();

    assert_eq!(record.id(), OpId::of(record.as_bytes()));
    assert_eq!(operation.encode().unwrap().id(), record.id());
}

#[hegel::test]
fn unknown_members_at_a_supported_version_are_corrupt(tc: TestCase) {
    let operation = tc.draw(operation());
    let extra = tc.draw(
        gs::btree_maps(gs::from_regex("[a-z]{1,8}"), text())
            .min_size(1)
            .max_size(3),
    );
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
    tc.assume(members.len() > object.iter().count());
    let bytes = canonicalize(&Value::Object(Object::new(members).unwrap())).unwrap();

    let error = Record::parse(&bytes).unwrap_err();

    assert!(matches!(error, Error::Json(trail_jcs::Error::Decode(_))));
}
