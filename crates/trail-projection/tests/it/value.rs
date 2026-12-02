use trail_jcs::Value;
use trail_op::OpKind;
use trail_payload::{Part, PartValue};

use crate::support::{Build, Op, create_op, id};

#[test]
fn a_projection_gives_each_part_its_value() {
    let relation = format!("relation:blocked_by:{}", id(4));
    let other = format!("relation:blocked_by:{}", id(5));
    let mut build = Build::new(create_op("First", None));
    build.add(Op::new(OpKind::SetBody, 2, r#"{"body":"b"}"#));
    build.add(Op::new(
        OpKind::AddRelation,
        3,
        &format!(r#"{{"relation":"blocked_by","peer":"{}"}}"#, id(4)),
    ));
    let projection = build.project();
    let value = |part: &str| projection.value_for(&part.parse::<Part>().unwrap());

    assert_eq!(
        value("field:title"),
        Some(PartValue::Field(Value::String("First".to_owned())))
    );
    assert_eq!(value("field:priority"), Some(PartValue::Field(Value::Null)));
    assert_eq!(value("body"), Some(PartValue::Body("b".to_owned())));
    assert_eq!(value(&relation), Some(PartValue::Relation(true)));
    assert_eq!(value(&other), Some(PartValue::Relation(false)));
    assert_eq!(
        value("placement"),
        projection.placement.clone().map(PartValue::Placement)
    );
    assert!(projection.placement.is_some());
}
