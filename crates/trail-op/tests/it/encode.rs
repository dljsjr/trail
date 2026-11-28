use trail_id::OpId;
use trail_jcs::Error as JsonError;
use trail_nonce::Nonce;
use trail_op::{CanonicalObject, Error, Form, OpKind, Operation, Record, Source};

use crate::support::{Members, id};

fn sample() -> Operation {
    let record = Record::parse(&Members::task_create().bytes()).unwrap();
    let Form::Understood(operation) = record.form() else {
        panic!("not understood");
    };
    operation.clone()
}

#[test]
fn encodes_the_canonical_bytes_of_the_envelope() {
    let nonce = Nonce::generate();
    let operation = Operation {
        nonce: Some(nonce),
        ..sample()
    };
    let expected = Members::task_create()
        .set("nonce", format!(r#""{nonce}""#))
        .bytes();

    let record = operation.encode().unwrap();

    assert_eq!(record.as_bytes(), expected);
    assert_eq!(record.id(), OpId::of(&expected));
}

#[test]
fn an_encoded_record_parses_back_to_the_operation() {
    let resolved = id(7).parse().unwrap();
    let operation = Operation {
        kind: OpKind::SetBody,
        entity: Some(id(3).parse().unwrap()),
        lamport: 5,
        resolves: vec![resolved],
        source: Source::ManualEdit,
        meta: Some(CanonicalObject::from_bytes(br#"{"k":[1,"x"]}"#).unwrap()),
        payload: CanonicalObject::from_bytes(br#"{"body":"text"}"#).unwrap(),
        ..sample()
    };

    let record = operation.encode().unwrap();

    assert_eq!(record.form(), &Form::Understood(operation));
    assert_eq!(Record::parse(record.as_bytes()).unwrap(), record);
}

#[test]
fn writes_no_resolves_and_no_meta_when_there_are_none() {
    let record = sample().encode().unwrap();

    let text = String::from_utf8(record.as_bytes().to_vec()).unwrap();
    assert!(!text.contains("resolves"), "{text}");
    assert!(!text.contains("meta"), "{text}");
}

#[test]
fn refuses_to_write_what_a_reader_would_reject() {
    let merge_with_nonce = Operation {
        source: Source::Merge,
        author: None,
        ..sample()
    };
    let lamport_zero = Operation {
        lamport: 0,
        ..sample()
    };
    let create_with_entity = Operation {
        entity: Some(id(3).parse().unwrap()),
        ..sample()
    };

    assert_eq!(
        merge_with_nonce.encode().unwrap_err(),
        Error::ForbiddenMember("nonce")
    );
    assert!(matches!(
        lamport_zero.encode().unwrap_err(),
        Error::WrongForm {
            member: "lamport",
            ..
        }
    ));
    assert_eq!(
        create_with_entity.encode().unwrap_err(),
        Error::ForbiddenMember("entity")
    );
}

#[test]
fn refuses_an_integer_that_json_cannot_hold_exactly() {
    let operation = Operation {
        ts: 1 << 53,
        ..sample()
    };

    assert!(matches!(
        operation.encode().unwrap_err(),
        Error::WrongForm { member: "ts", .. }
    ));
}

#[test]
fn refuses_a_payload_that_makes_the_record_too_deep() {
    let nested = |arrays: usize| format!(r#"{{"x":{}{}}}"#, "[".repeat(arrays), "]".repeat(arrays));
    let with_payload_depth = |arrays: usize| Operation {
        payload: CanonicalObject::from_bytes(nested(arrays).as_bytes()).unwrap(),
        ..sample()
    };

    assert!(with_payload_depth(126).encode().is_ok());
    assert_eq!(
        with_payload_depth(127).encode().unwrap_err(),
        Error::Json(JsonError::TooDeep)
    );
}
