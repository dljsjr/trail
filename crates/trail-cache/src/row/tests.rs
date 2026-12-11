#![allow(clippy::unwrap_used)]

use trail_backend_gix::CommitMeta;
use trail_nonce::Nonce;
use trail_op::{Author, EntityType, OpKind, Operation, OperationData, Origin, Record, Subject};
use trail_payload::{encode_create, encode_set_body};
use trail_schema::Schema;
use trail_store::{NewOperation, NewOrigin, Store};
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
    assert_eq!(task.parent, project);
    assert_eq!(task.kind.as_str(), "TASK");
    assert_eq!(projected.body(), Some("Body\n"));
}

#[test]
fn a_staged_projection_checks_new_references_and_matches_the_published_log() {
    let schema = Schema::format_1();
    let fixture = GixFixture::new();
    let store = Store::init(fixture.open(), &META, |_| {}).unwrap();
    // The old task's project and author aren't in the tree.
    let create = create(&schema);
    let task = create.entity();
    append_records(|| fixture.open(), &[create]);
    let mut lock = store.lock(|_| {}).unwrap();
    let mut txn = lock.txn().unwrap();
    let ts = 1000_u64.try_into().unwrap();
    let identity = NewOperation {
        kind: OpKind::Create,
        origin: NewOrigin::CreateIdentity,
        payload: trail_op::CanonicalObject::from_bytes(br#"{"fields":{"name":"Author"}}"#).unwrap(),
        ts,
        resolves: BTreeSet::new(),
    };
    let author = txn
        .append(EntityType::Identity, None, vec![identity])
        .unwrap()
        .entity();
    let edit = NewOperation {
        kind: OpKind::SetBody,
        origin: NewOrigin::Command(author),
        payload: encode_set_body("Edited".into()).unwrap(),
        ts,
        resolves: BTreeSet::new(),
    };
    txn.append(EntityType::Task, Some(task), vec![edit])
        .unwrap();
    let staged = txn.prepare().unwrap();
    let rejected = staged
        .staged_logs()
        .unwrap()
        .find_map(|log| Projected::read_staged(&schema, log.unwrap(), |_, _| false).err());
    assert!(matches!(rejected, Some(trail_entity::Error::Log {
        entity, source: trail_schema::LogError::MissingReference { kind: EntityType::Identity, target, .. }
    }) if entity == task && target == author));

    let projected = staged
        .staged_logs()
        .unwrap()
        .map(|log| {
            Projected::read_staged(&schema, log.unwrap(), |kind, id| {
                staged.contains_staged(kind, id)
            })
            .unwrap()
        })
        .collect::<Vec<_>>();
    staged.publish(&META).unwrap().confirm().unwrap();
    let head = store.head().unwrap();
    for projection in projected {
        let row = projection.row();
        let stored = head
            .log_location(row.kind(), row.id)
            .unwrap()
            .unwrap()
            .read()
            .unwrap();
        let rebuilt = Projected::read(&schema, row.kind(), stored).unwrap();
        assert_eq!(rebuilt.row(), row);
        assert_eq!(rebuilt.body(), projection.body());
    }
}

#[test]
fn a_row_is_keyed_to_the_exact_log_tree() {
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
    assert_eq!(projected.body(), Some("Changed\n"));
}

#[test]
fn a_project_row_keeps_its_key_and_leaves_its_body_apart() {
    let schema = Schema::format_1();
    let create = Record::parse(br#"{"author":"0000000000000000000000000000000000000000000000000000","lamport":1,"nonce":"00000000000000000000000000","op":"create","payload":{"body":"Project body","fields":{"description":"Project descriptor","key":"APP","name":"Application","status":"paused","when_to_read":"Read for tasks"}},"source":"command","ts":1,"type":"project","v":1}"#).unwrap();

    let projected = Projected::read(&schema, EntityType::Project, stored(&[create])).unwrap();

    let RowData::Project(project) = &projected.row().data else {
        panic!("expected project data");
    };
    assert_eq!(project.key.as_str(), "APP");
    assert_eq!(projected.body(), Some("Project body"));
    let encoded = crate::codec::encode(projected.row()).unwrap();
    assert_eq!(
        crate::codec::decode(&schema, &encoded).unwrap(),
        *projected.row()
    );
}

#[test]
fn an_identity_row_keeps_its_names_and_needs_no_body_record() {
    let schema = Schema::format_1();
    let create = Record::parse(br#"{"lamport":1,"nonce":"00000000000000000000000000","op":"create","payload":{"fields":{"aliases":["C. Example"],"email":"cache@example.com","name":"Cache Example"}},"source":"command","ts":1,"type":"identity","v":1}"#).unwrap();

    let projected = Projected::read(&schema, EntityType::Identity, stored(&[create])).unwrap();

    let RowData::Identity(identity) = &projected.row().data else {
        panic!("expected identity data");
    };
    assert_eq!(identity.name.as_str(), "Cache Example");
    assert_eq!(identity.aliases, ["C. Example"]);
    assert_eq!(projected.body(), None);
    let encoded = crate::codec::encode(projected.row()).unwrap();
    assert_eq!(
        crate::codec::decode(&schema, &encoded).unwrap(),
        *projected.row()
    );
}

#[test]
fn encoded_rows_keep_the_projection_but_not_the_body() {
    use crate::codec;

    let schema = Schema::format_1();
    let stored = stored(&[create(&schema)]);
    let projected = Projected::read(&schema, EntityType::Task, stored).unwrap();

    let bytes = codec::encode(projected.row()).unwrap();

    assert!(!bytes.windows(5).any(|window| window == b"Body\n"));
    assert_eq!(codec::decode(&schema, &bytes).unwrap(), *projected.row());
}

#[test]
fn encoded_rows_preserve_conflict_bases_and_distinct_ordered_sides() {
    use trail_jcs::Value;
    use trail_payload::{Conflict, ConflictPart, encode_concurrent_conflict, encode_set_field};

    let schema = Schema::format_1();
    for part in [
        ConflictPart::Field(trail_schema::fields::TITLE),
        ConflictPart::Field(trail_schema::fields::ASSIGNEE),
        ConflictPart::Body,
        ConflictPart::Parent,
    ] {
        let create = create(&schema);
        let id = create.entity();
        let record = |lamport: u64, kind, origin, payload| {
            Operation::new(
                EntityType::Task,
                kind,
                Subject::Change(id),
                origin,
                OperationData {
                    lamport: lamport.try_into().unwrap(),
                    resolves: BTreeSet::new(),
                    ts: (lamport * 1_000).try_into().unwrap(),
                    payload,
                },
            )
            .unwrap()
            .encode()
            .unwrap()
        };
        let change = |lamport, content: &str| {
            let (kind, payload) = match &part {
                ConflictPart::Field(name) if name == &trail_schema::fields::ASSIGNEE => (
                    OpKind::SetField,
                    encode_set_field(
                        name.clone(),
                        Value::String(EntityId::from_bytes([lamport as u8; 32]).to_string()),
                    )
                    .unwrap(),
                ),
                ConflictPart::Field(name) => (
                    OpKind::SetField,
                    encode_set_field(name.clone(), Value::String(content.into())).unwrap(),
                ),
                ConflictPart::Body => (OpKind::SetBody, encode_set_body(content.into()).unwrap()),
                ConflictPart::Parent => {
                    let assign = trail_payload::Assignment::Parent(EntityId::from_bytes(
                        [lamport as u8; 32],
                    ));
                    let (kind, payload) = trail_payload::encode_assignment(assign).unwrap();
                    (kind.into(), payload)
                }
            };
            record(
                lamport,
                kind,
                Origin::Command {
                    nonce: Nonce::generate().unwrap(),
                    author: Author::Identity(EntityId::from_bytes([2; 32])),
                },
                payload,
            )
        };
        let sides = [change(2, "ours"), change(3, "theirs"), change(4, "another")];
        let payload = encode_concurrent_conflict(
            id,
            &Conflict {
                parents: sides.iter().map(Record::id).collect(),
                base: create.id(),
                part,
            },
        )
        .unwrap();
        let observation = record(5, OpKind::Conflict, Origin::Merge, payload);
        let [left, right, third] = sides;
        let projected = Projected::read(
            &schema,
            EntityType::Task,
            stored(&[create, left, right, third, observation]),
        )
        .unwrap();
        let RowData::Task(task) = &projected.row().data else {
            panic!("expected task data");
        };
        assert_eq!(task.conflicts.len(), 1);

        let bytes = crate::codec::encode(projected.row()).unwrap();

        assert_eq!(
            crate::codec::decode(&schema, &bytes).unwrap(),
            *projected.row()
        );
    }
}

fn stored(records: &[Record]) -> StoredLog {
    let fixture = GixFixture::new();
    let store = Store::init(fixture.open(), &META, |_| {}).unwrap();
    append_records(|| fixture.open(), records);
    let record = records.first().unwrap();
    store
        .snapshot()
        .unwrap()
        .log(record.entity_type(), record.entity())
        .unwrap()
        .unwrap()
}
