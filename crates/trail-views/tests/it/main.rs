// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::unwrap_used)]

use trail_backend_gix::CommitMeta;
use trail_id::EntityId;
use trail_op::{CanonicalObject, EntityType, OpKind};
use trail_payload::{Relation, encode_create, encode_relation};
use trail_schema::Schema;
use trail_store::{NewOperation, NewOrigin, Store};
use trail_testkit::GixFixture;
use trail_views::State;

const META: CommitMeta<'static> = CommitMeta {
    name: "Test User",
    email: "test@example.com",
    seconds: 0,
    message: "Append test changes",
};

fn author(store: &Store) -> EntityId {
    store
        .snapshot()
        .unwrap()
        .logs(EntityType::Identity)
        .unwrap()[0]
        .entity
}

/// Appends one change to the history of `entity`, or creates an entity,
/// through the store's own writer.
fn append(
    store: &Store,
    ty: EntityType,
    entity: Option<EntityId>,
    (kind, payload): (OpKind, CanonicalObject),
) -> EntityId {
    let lock = store.lock(|_| {}).unwrap();
    let mut txn = lock.txn().unwrap();
    let operation = NewOperation {
        kind,
        payload,
        origin: if ty == EntityType::Identity {
            NewOrigin::CreateIdentity
        } else {
            NewOrigin::Command(author(store))
        },
        ts: 1_u64.try_into().unwrap(),
        resolves: Default::default(),
    };
    let entity = txn.append(ty, entity, vec![operation]).unwrap()[0].entity();
    txn.commit(&META, &mut ()).unwrap();
    entity
}

fn project(store: &Store, key: &str) -> EntityId {
    let draft = trail_project::Draft::new(key.parse().unwrap(), key.parse().unwrap(), None, None);
    let create = encode_create(draft.create()).unwrap();
    append(store, EntityType::Project, None, (OpKind::Create, create))
}

fn task(store: &Store, schema: &Schema, project: EntityId) -> EntityId {
    let draft = trail_task::Draft {
        title: "Task".parse().unwrap(),
        kind: None,
        priority: None,
        body: None,
    };
    let create = draft.create(schema, project, None, author(store)).unwrap();
    let create = encode_create(create).unwrap();
    append(store, EntityType::Task, None, (OpKind::Create, create))
}

#[test]
fn the_peers_of_each_relation_type_are_in_the_order_of_their_labels() {
    let repo = GixFixture::new();
    let store = Store::init(repo.open(), &META, |_| {}, &mut ()).unwrap();
    append(
        &store,
        EntityType::Identity,
        None,
        (
            OpKind::Create,
            CanonicalObject::from_bytes(br#"{"fields":{"name":"Test User"}}"#).unwrap(),
        ),
    );
    let schema = Schema::format_1();
    let (app, zed) = (project(&store, "APP"), project(&store, "ZED"));
    let subject = task(&store, &schema, app);
    // Peers whose labels sort another way than their ids do.
    let (first, last) = loop {
        let last = task(&store, &schema, zed);
        let first = task(&store, &schema, app);
        if last < first {
            break (first, last);
        }
    };
    let blocked_by = schema.parse_relation_type("blocked_by").unwrap();
    for peer in [last, first] {
        let relation = Relation {
            relation: blocked_by.clone(),
            peer,
        };
        let add = encode_relation(relation).unwrap();
        append(
            &store,
            EntityType::Task,
            Some(subject),
            (OpKind::AddRelation, add),
        );
    }

    let view = State::read(&store, &schema).unwrap().view(&schema).unwrap();

    let shown = view.tasks.iter().find(|task| task.id == subject).unwrap();
    let peers: Vec<_> = shown.relations[&blocked_by]
        .iter()
        .map(|peer| peer.id)
        .collect();
    assert_eq!(peers, [first, last]);
    assert_eq!(shown.relations.len(), 1);
}
