#![allow(clippy::unwrap_used)]

use trail_backend_gix::CommitMeta;
use trail_nonce::Nonce;
use trail_op::{
    Author, EntityType, OpKind, Operation, OperationData, OrderedRecords, Origin, Subject,
};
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
    let checked = trail_entity::task(&schema, id, OrderedRecords::new([create]).unwrap()).unwrap();

    let (row, body) = TaskRow::split(checked.entity);

    assert_eq!(row.id, id);
    assert_eq!(row.title.as_str(), "Café");
    assert_eq!(row.placement.project, project);
    assert_eq!(body, "Body\n");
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
    let fixture = GixFixture::new();
    let store = Store::init(fixture.open(), &META, |_| {}, &mut ()).unwrap();
    append_records(|| fixture.open(), &[create, later]);
    let snapshot = store.snapshot().unwrap();
    let stored = snapshot.log(EntityType::Task, id).unwrap().unwrap();
    let tree = stored.object_id();

    let projected = Projected::read_task(&schema, stored).unwrap();

    assert_eq!(projected.row().log_tree, tree);
    assert_eq!(projected.row().highest_lamport, 7);
    assert_eq!(projected.body(), "Changed\n");
}
