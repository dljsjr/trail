// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::unwrap_used)]

use trail_backend_gix::CommitMeta;
use trail_id::EntityId;
use trail_op::{CanonicalObject, EntityType, OpKind};
use trail_payload::{Relation, encode_create, encode_relation};
use trail_schema::Schema;
use trail_store::{NewOperation, NewOrigin, Store};
use trail_testkit::GixFixture;
use trail_views::{RuleConflict, RuleTask, State};

mod cache;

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
    let mut lock = store.lock(|_| {}).unwrap();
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
    let entity = txn.append(ty, entity, vec![operation]).unwrap().entity();
    txn.commit(&META).unwrap().confirm(&mut ()).unwrap();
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

fn initialized_store() -> (GixFixture, Store) {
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
    (repo, store)
}

#[test]
fn validation_reads_the_same_tip_as_the_staged_commands() {
    let (_repo, store) = initialized_store();
    let schema = Schema::format_1();
    let staging = store.staging().unwrap();
    let old = store.tip().unwrap();
    let added = project(&store, "APP");
    assert_ne!(store.tip().unwrap(), old);

    let state = State::read_snapshot(staging.snapshot(), &schema).unwrap();

    assert_eq!(staging.snapshot().tip(), old);
    assert!(
        state
            .project_state()
            .projects()
            .all(|project| project.entity.id != added)
    );
}

#[test]
fn a_selected_task_retains_its_log_location_after_the_tip_changes() {
    let (_repo, store) = initialized_store();
    let schema = Schema::format_1();
    let project = project(&store, "APP");
    let id = task(&store, &schema, project);
    let snapshot = store.snapshot().unwrap();
    let original = snapshot.log_id(EntityType::Task, id).unwrap();
    let state = State::read_snapshot(&snapshot, &schema).unwrap();
    let selected = state.select_task(&id.to_string().parse().unwrap()).unwrap();
    let body = trail_payload::encode_set_body("Changed after selection".into()).unwrap();
    append(&store, EntityType::Task, Some(id), (OpKind::SetBody, body));

    assert_ne!(
        store.snapshot().unwrap().log_id(EntityType::Task, id),
        Some(original)
    );
    assert_eq!(selected.object_id(), original);
    assert_eq!(selected.view(&schema).unwrap().body, "");
}

#[test]
fn self_links_form_singleton_cycles_but_mixed_and_related_links_do_not() {
    let (_repo, store) = initialized_store();
    let schema = Schema::format_1();
    let project = project(&store, "APP");
    let [looped, a, b] = [(); 3].map(|()| task(&store, &schema, project));
    let blocked_by = schema.blocker_relation();
    let depends_on = schema.dependency_relation();
    let related = schema.parse_relation_type("related").unwrap();
    for (from, relation, peer) in [
        (looped, blocked_by, looped),
        (looped, depends_on, looped),
        (a, blocked_by, b),
        (b, depends_on, a),
        (a, &related, a),
    ] {
        let payload = encode_relation(Relation {
            relation: relation.clone(),
            peer,
        })
        .unwrap();
        append(
            &store,
            EntityType::Task,
            Some(from),
            (OpKind::AddRelation, payload),
        );
    }

    let view = State::read(&store, &schema).unwrap().view(&schema).unwrap();

    let shown = view.tasks.iter().find(|task| task.id == looped).unwrap();
    let participant = RuleTask {
        id: looped,
        key: shown.key.clone(),
    };
    assert_eq!(
        shown.rule_conflicts,
        [blocked_by, depends_on].map(|relation| RuleConflict::Cycle {
            relation: relation.clone(),
            tasks: vec![participant.clone()].into(),
        })
    );
    for conflict in &shown.rule_conflicts {
        assert_eq!(conflict.participants().collect::<Vec<_>>(), [looped]);
    }
    for task in view.tasks.iter().filter(|task| task.id != looped) {
        assert!(task.rule_conflicts.is_empty());
    }
}

#[test]
fn a_proposed_task_view_includes_its_new_author_and_disambiguates_its_peers() {
    let (_repo, store) = initialized_store();
    let schema = Schema::format_1();
    let project = project(&store, "APP");
    let blocker = task(&store, &schema, project);
    let state = State::read(&store, &schema).unwrap();
    let mut proposed = state.task(blocker).unwrap().entity.clone();
    let encoded = blocker.to_string();
    let prefix = &encoded[..4];
    proposed.id = [format!("{prefix:0<51}g"), format!("{prefix:0<52}")]
        .iter()
        .map(|id| id.parse().unwrap())
        .find(|&id| id != blocker)
        .unwrap();
    proposed.status = schema.parse_task_status("COMPLETE").unwrap();
    proposed.resolution = Some(schema.parse_task_resolution("DONE").unwrap());
    proposed
        .relations
        .insert(schema.blocker_relation().clone(), [blocker].into());
    let author = EntityId::from_bytes([1; 32]);
    let author_names = trail_identity_labels::IdentityNames {
        name: "Staged Author",
        aliases: Vec::new(),
    };
    proposed.reporter = author;

    let view = state
        .proposed_task_view(&schema, &proposed, Some((author, author_names)))
        .unwrap();

    assert_eq!(view.reporter.name.as_deref(), Some("Staged Author"));
    let [
        RuleConflict::OpenBlocker {
            task,
            blocker: peer,
        },
    ] = view.rule_conflicts.as_slice()
    else {
        panic!("expected one open blocker: {:?}", view.rule_conflicts);
    };
    assert_eq!(task.id, proposed.id);
    assert_eq!(task.key, view.key);
    assert_eq!(peer.id, blocker);
    let common = format!("APP-{prefix}");
    assert!(task.key.starts_with(&common));
    assert!(peer.key.starts_with(&common));
    assert_ne!(task.key, common);
    assert_ne!(peer.key, common);
    assert_ne!(task.key, peer.key);
}

#[test]
fn the_peers_of_each_relation_type_are_in_the_order_of_their_labels() {
    let (_repo, store) = initialized_store();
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
