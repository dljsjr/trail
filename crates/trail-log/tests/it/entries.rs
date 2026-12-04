use trail_log::{Error, Log};
use trail_op::{EntityType, OpKind};
use trail_payload::Payload;

use crate::support::{create, encode, entity_of, operation, set_body};

#[test]
fn an_entry_gives_its_record_and_decoded_payload() {
    let create = create();
    let record = set_body(entity_of(&create), 2, "a");
    let log = Log::new(EntityType::Task, [record.clone(), create]).unwrap();

    let entry = &log.entries()[1];
    assert_eq!(entry.record(), &record);
    assert_eq!(entry.payload(), &Payload::SetBody("a".to_owned()));
}

#[test]
fn an_unknown_payload_member_invalidates_the_log() {
    let create = create();
    let unknown = encode(&operation(
        OpKind::SetBody,
        Some(entity_of(&create)),
        2,
        r#"{"body":"a","format":"markdown"}"#,
    ));

    let Err(Error::InvalidPayload {
        operation,
        source: trail_payload::Error::Json(trail_jcs::Error::Decode(source)),
    }) = Log::new(EntityType::Task, [create, unknown.clone()])
    else {
        panic!("expected an invalid payload");
    };
    assert_eq!(operation, unknown.id());
    assert!(
        source.to_string().contains("unknown field `format`"),
        "{source}"
    );
}
