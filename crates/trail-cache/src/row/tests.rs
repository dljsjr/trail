#![allow(clippy::unwrap_used)]

use trail_backend_gix::CommitMeta;
use trail_nonce::Nonce;
use trail_op::{Author, EntityType, OpKind, Operation, OperationData, Origin, Record, Subject};
use trail_payload::{encode_create, encode_set_body};
use trail_schema::Schema;
use trail_store::Store;
use trail_task::Draft;
use trail_testkit::{GixFixture, append_records};

const META: CommitMeta<'static> = CommitMeta {
    name: "Cache Test",
    email: "cache@test.example",
    seconds: 0,
    message: "Build cache fixture",
};

use super::*;

fn create(schema: &Schema) -> trail_op::Record {
    let project = EntityId::from_bytes([1; 32]);
    let author = EntityId::from_bytes([2; 32]);
    let draft = Draft {
        title: "Café".parse().unwrap(),
        kind: None,
        priority: None,
        body: Some("Body\n".parse().unwrap()),
    };
    Operation::new(
        EntityType::Task,
        OpKind::Create,
        Subject::Create,
        Origin::Command {
            nonce: Nonce::generate().unwrap(),
            author: Author::Identity(author),
        },
        OperationData {
            lamport: 1_u64.try_into().unwrap(),
            resolves: BTreeSet::new(),
            ts: 1000_u64.try_into().unwrap(),
            payload: encode_create(draft.create(schema, project, None, author).unwrap()).unwrap(),
        },
    )
    .unwrap()
    .encode()
    .unwrap()
}

#[test]
fn a_checked_task_has_a_compact_row_and_a_separate_body() {
    let schema = Schema::format_1();
    let create = create(&schema);
    let id = create.entity();
    let project = EntityId::from_bytes([1; 32]);
    let stored = stored(&[create]);
    let projected = Projected::read(&schema, EntityType::Task, stored).unwrap();

    assert_eq!(projected.row().id, id);
    let RowData::Task(task) = &projected.row().data else {
        panic!("expected task data");
    };
    assert_eq!(task.title.as_str(), "Café");
    assert_eq!(task.placement.project, project);
    assert_eq!(projected.body(), Some("Body\n"));
}

#[test]
fn a_row_records_its_log_tree_and_the_last_lamport_time() {
    let schema = Schema::format_1();
    let create = create(&schema);
    let id = create.entity();
    let later = Operation::new(
        EntityType::Task,
        OpKind::SetBody,
        Subject::Change(id),
        Origin::Command {
            nonce: Nonce::generate().unwrap(),
            author: Author::Identity(EntityId::from_bytes([2; 32])),
        },
        OperationData {
            lamport: 7_u64.try_into().unwrap(),
            resolves: BTreeSet::new(),
            ts: 1_u64.try_into().unwrap(),
            payload: encode_set_body("Changed\n".to_owned()).unwrap(),
        },
    )
    .unwrap()
    .encode()
    .unwrap();
    let stored = stored(&[create, later]);
    let tree = stored.object_id();

    let projected = Projected::read(&schema, EntityType::Task, stored).unwrap();

    assert_eq!(projected.row().log_tree, tree);
    assert_eq!(projected.row().highest_lamport, 7);
    assert_eq!(projected.body(), Some("Changed\n"));
}

#[test]
fn a_project_row_keeps_its_key_and_leaves_its_body_apart() {
    let schema = Schema::format_1();
    let create = Record::parse(br#"{"author":"0000000000000000000000000000000000000000000000000000","lamport":1,"nonce":"00000000000000000000000000","op":"create","payload":{"body":"Project body","fields":{"key":"APP","name":"Application"}},"source":"command","ts":1,"type":"project","v":1}"#).unwrap();

    let projected = Projected::read(&schema, EntityType::Project, stored(&[create])).unwrap();

    let RowData::Project(project) = &projected.row().data else {
        panic!("expected project data");
    };
    assert_eq!(project.key.as_str(), "APP");
    assert_eq!(projected.body(), Some("Project body"));
}

#[test]
fn an_identity_row_keeps_its_names_and_needs_no_body_record() {
    let schema = Schema::format_1();
    let create = Record::parse(br#"{"lamport":1,"nonce":"00000000000000000000000000","op":"create","payload":{"fields":{"aliases":["C. Example"],"name":"Cache Example"}},"source":"command","ts":1,"type":"identity","v":1}"#).unwrap();

    let projected = Projected::read(&schema, EntityType::Identity, stored(&[create])).unwrap();

    let RowData::Identity(identity) = &projected.row().data else {
        panic!("expected identity data");
    };
    assert_eq!(identity.name.as_str(), "Cache Example");
    assert_eq!(identity.aliases, ["C. Example"]);
    assert_eq!(projected.body(), None);
}

fn stored(records: &[Record]) -> StoredLog {
    let fixture = GixFixture::new();
    let store = Store::init(fixture.open(), &META, |_| {}, &mut ()).unwrap();
    append_records(|| fixture.open(), records);
    let record = records.first().unwrap();
    store
        .snapshot()
        .unwrap()
        .log(record.entity_type(), record.entity())
        .unwrap()
        .unwrap()
}
