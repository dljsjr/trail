use trail_op::OpKind;

use crate::support::{Build, Op, create_op};

fn body(lamport: u64, ts: u64) -> Op {
    Op::new(OpKind::SetBody, lamport, r#"{"body":"x"}"#).ts(ts)
}

#[test]
fn created_at_is_the_ts_of_the_create_and_updated_at_the_highest_ts() {
    let mut build = Build::new(create_op("First", None).ts(500));
    build.add(body(2, 900));
    build.add(body(3, 700));

    let projection = build.project();
    assert_eq!(projection.created_at.map(|time| time.millis()), Some(500));
    assert_eq!(projection.updated_at.map(|time| time.millis()), Some(900));
}

#[test]
fn a_ts_that_goes_backward_changes_neither_the_order_nor_the_state() {
    let mut build = Build::new(create_op("First", None).ts(500));
    build.add(Op::new(OpKind::SetBody, 2, r#"{"body":"first"}"#).ts(900));
    build.add(Op::new(OpKind::SetBody, 3, r#"{"body":"second"}"#).ts(100));

    let projection = build.project();
    assert_eq!(projection.body, "second");
    assert_eq!(projection.created_at.map(|time| time.millis()), Some(500));
    assert_eq!(projection.updated_at.map(|time| time.millis()), Some(900));
}

#[test]
fn a_log_of_only_a_create_was_updated_when_it_was_created() {
    let projection = Build::new(create_op("First", None).ts(500)).project();
    assert_eq!(projection.updated_at.map(|time| time.millis()), Some(500));
}
