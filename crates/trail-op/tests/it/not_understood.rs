use trail_jcs::Error as JsonError;
use trail_op::{Error, NewerData, Record};

use crate::support::Members;

#[test]
fn an_unsupported_version_type_or_op_stops_decoding() {
    for (name, value) in [("v", "4"), ("type", r#""sprint""#), ("op", r#""teleport""#)] {
        let bytes = Members::task_create().set(name, value).bytes();
        assert_eq!(Record::parse(&bytes), Err(Error::NewerOperation(NewerData)));
    }
}

#[test]
fn move_is_not_supported() {
    let bytes = Members::task_create()
        .set("op", r#""move""#)
        .set("entity", format!(r#""{}""#, crate::support::id(3)))
        .bytes();
    assert_eq!(Record::parse(&bytes), Err(Error::NewerOperation(NewerData)));
}

#[test]
fn an_unknown_header_does_not_require_the_rest_of_the_current_envelope() {
    assert_eq!(
        Record::parse(br#"{"op":"create","type":"task","v":4}"#),
        Err(Error::NewerOperation(NewerData))
    );
}

#[test]
fn a_noncanonical_unsupported_record_is_corrupt_not_newer() {
    let bytes = br#"{"op": "teleport","type":"task","v":1}"#;
    assert_eq!(
        Record::parse(bytes),
        Err(Error::Json(JsonError::NotCanonical))
    );
}
