use trail_op::Record;
use trail_payload::{Part, PartValue, decode, encode_assignment};

use crate::support::payload;
use trail_op::{EntityType, OpKind};

use crate::support::id;

fn task_change(revision: u64, kind: &str, payload: &str) -> Result<Record, trail_op::Error> {
    let entity = id(2);
    let (author, nonce, source) = if kind == "resolve" || kind == "conflict" {
        (String::new(), "", "merge")
    } else {
        (
            format!(r#""author":"{}","#, id(1)),
            r#""nonce":"00000000000000000000000000","#,
            "command",
        )
    };
    Record::parse(
        format!(
            r#"{{{author}"entity":"{entity}","lamport":2,{nonce}"op":"{kind}","payload":{payload},"source":"{source}","ts":0,"type":"task","v":{revision}}}"#,
        )
        .as_bytes(),
    )
}

fn moved(revision: u64, payload: &str) -> Result<Record, trail_op::Error> {
    task_change(revision, "move", payload)
}

#[test]
fn a_revision_three_creation_reads_the_fields_and_parent() {
    let author = id(1);
    let parent = id(2);
    let payload = format!(r#"{{"fields":{{"kind":"BUG"}},"parent":"{parent}"}}"#);
    let record = Record::parse(
        format!(
            r#"{{"author":"{author}","lamport":1,"nonce":"00000000000000000000000000","op":"create","payload":{payload},"source":"command","ts":0,"type":"task","v":3}}"#,
        )
        .as_bytes(),
    )
    .unwrap();

    let result = decode(record.operation());

    assert!(result.is_ok(), "{result:?}");
}

#[test]
fn the_initial_parts_of_a_legacy_subtask_use_its_parent_and_task_kind() {
    let parent = id(2);
    let project = id(3);
    let create = payload(
        EntityType::Task,
        OpKind::Create,
        &format!(
            r#"{{"fields":{{}},"placement":{{"kind":"SUBTASK","parent":"{parent}","project":"{project}"}}}}"#
        ),
    );

    let part: Part = "parent".parse().unwrap();
    let value: Option<PartValue> = create.value_for(&part).map(PartValue::from);

    assert_eq!(value, Some(PartValue::Parent(parent.parse().unwrap())));
    assert_eq!(
        create
            .value_for(&"field:kind".parse().unwrap())
            .map(PartValue::from),
        Some(PartValue::Field(Some(trail_jcs::Value::String(
            "TASK".into()
        )))),
    );
}

#[test]
fn a_move_reads_a_parent_id_at_revision_three() {
    let record = moved(3, &format!(r#"{{"parent":"{}"}}"#, id(3))).unwrap();

    let change = decode(record.operation()).unwrap();
    assert!(matches!(
        change.value_for(&Part::Parent),
        Some(PartValue::Parent(parent)) if parent == id(3).parse().unwrap()
    ));
}

#[test]
fn a_move_needs_just_the_destination_id() {
    let parent = id(3);
    for payload in [
        "{}".to_owned(),
        r#"{"parent":null}"#.to_owned(),
        r#"{"parent":"short"}"#.to_owned(),
        format!(r#"{{"parent":"{parent}","project":"{parent}"}}"#),
    ] {
        let record = moved(3, &payload).unwrap();
        assert!(decode(record.operation()).is_err(), "{payload}");
    }
}

#[test]
fn task_changes_on_parent_or_kind_require_revision_three() {
    let entity = id(2);
    let base = id(3);
    let targets = |part| format!(r#"[{{"entity":"{entity}","part":"{part}"}}]"#);
    let mut changes = vec![
        ("move", format!(r#"{{"parent":"{base}"}}"#)),
        ("set_field", r#"{"field":"kind","value":"TASK"}"#.into()),
    ];
    for part in ["parent", "field:kind"] {
        let targets = targets(part);
        changes.push(("conflict", format!(r#"{{"kind":"concurrent","metadata":{{"base":"{base}"}},"parents":["{base}"],"targets":{targets}}}"#)));
        changes.push((
            "resolve",
            format!(r#"{{"parents":[],"targets":{targets}}}"#),
        ));
    }

    for (kind, payload) in changes {
        assert!(
            matches!(
                task_change(1, kind, &payload),
                Err(trail_op::Error::WrongForm { member: "v", .. })
            ),
            "{kind} {payload}"
        );
        let record = task_change(3, kind, &payload).unwrap();
        assert!(decode(record.operation()).is_ok(), "{kind} {payload}");
        assert_eq!(record.operation().clone().encode().unwrap(), record);
    }
}

#[test]
fn revision_three_rejects_a_setter_for_another_part() {
    let peer = id(3);
    for (op, payload) in [
        ("set_body", r#"{"body":"text"}"#.to_owned()),
        (
            "set_field",
            r#"{"field":"title","value":"text"}"#.to_owned(),
        ),
        (
            "add_relation",
            format!(r#"{{"peer":"{peer}","relation":"related"}}"#),
        ),
    ] {
        assert!(
            matches!(
                task_change(3, op, &payload),
                Err(trail_op::Error::WrongForm { member: "v", .. })
            ),
            "{op} {payload}"
        );
    }
}

#[test]
fn a_move_assignment_writes_the_same_payload_and_kind() {
    let record = moved(3, &format!(r#"{{"parent":"{}"}}"#, id(3))).unwrap();
    let change = decode(record.operation()).unwrap();

    let (kind, payload) = encode_assignment(change.assignment().unwrap()).unwrap();

    assert_eq!(OpKind::from(kind), *record.operation().kind());
    assert_eq!(&payload, record.operation().payload());
}
