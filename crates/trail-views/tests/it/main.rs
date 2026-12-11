// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::unwrap_used)]

use std::{fs, os::unix::fs::MetadataExt};

use trail_backend_gix::{Commit, CommitMeta, Swap};
use trail_id::EntityId;
use trail_op::{CanonicalObject, EntityType, OpKind};
use trail_payload::{Relation, encode_create, encode_relation};
use trail_schema::Schema;
use trail_store::{NewOperation, NewOrigin, Store};
use trail_testkit::GixFixture;
use trail_views::{PinnedBoard, RuleConflict, RuleTask};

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
        .entity()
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
    txn.commit(&META).unwrap().confirm().unwrap();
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
    let store = Store::init(repo.open(), &META, |_| {}).unwrap();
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
    let staging = store.staging().unwrap();
    let old = store.tip().unwrap();
    let added = project(&store, "APP");
    assert_ne!(store.tip().unwrap(), old);

    let snapshot = staging.snapshot().unwrap();

    assert_eq!(snapshot.tip(), old);
    assert!(!snapshot.contains(EntityType::Project, added));
}

#[test]
fn a_selected_task_retains_its_log_location_after_the_tip_changes() {
    let (_repo, store) = initialized_store();
    let schema = Schema::format_1();
    let project = project(&store, "APP");
    let id = task(&store, &schema, project);
    let snapshot = store.snapshot().unwrap();
    let original = snapshot.log_id(EntityType::Task, id).unwrap();
    let board = {
        let lock = store.lock(|_| {}).unwrap();
        PinnedBoard::locked(&lock, &schema, |_| {}).unwrap()
    };
    let body = trail_payload::encode_set_body("Changed after selection".into()).unwrap();
    append(&store, EntityType::Task, Some(id), (OpKind::SetBody, body));

    assert_ne!(
        store.snapshot().unwrap().log_id(EntityType::Task, id),
        Some(original)
    );
    let history = board
        .history_task(&schema, &id.to_string().parse().unwrap())
        .unwrap();
    assert_eq!(board.tip(), snapshot.tip());
    assert_eq!(history.entity.body, "");
    assert_eq!(history.log.log().entries().len(), 1);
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

    let tasks = PinnedBoard::read(
        &store,
        &schema,
        |_| {},
        |_| {},
        |board| board.all_task_views(&schema),
    )
    .unwrap();

    let shown = tasks.iter().find(|task| task.summary.id == looped).unwrap();
    let participant = RuleTask {
        id: looped,
        key: Some(shown.summary.key.clone()),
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
    for task in tasks.iter().filter(|task| task.summary.id != looped) {
        assert!(task.rule_conflicts.is_empty());
    }
}

#[test]
fn a_new_tip_reuses_the_cache_for_the_same_tree_but_refreshes_a_new_cycle() {
    let (repo, store) = initialized_store();
    let schema = Schema::format_1();
    let project = project(&store, "APP");
    let [id, peer] = [(); 2].map(|()| task(&store, &schema, project));
    let reference = id.to_string().parse().unwrap();
    let show = || {
        PinnedBoard::read(
            &store,
            &schema,
            |_| {},
            |_| {},
            |board| board.task_view(&schema, &reference),
        )
        .unwrap()
    };
    let initial = show();
    assert!(initial.rule_conflicts.is_empty());
    let cache = repo.path().join("trail/cache");
    let path = cache.join("root");
    let root = fs::File::open(&path).unwrap();
    let before = store.tip().unwrap();
    let backend = repo.open();
    let guard = backend.lock(|_| {}).unwrap();
    let tree = backend.commit(before).unwrap().tree;
    let next = backend
        .write_commit(
            &guard,
            Commit {
                tree,
                parents: vec![before],
            },
            &META,
        )
        .unwrap();
    assert_eq!(
        backend
            .compare_and_swap(&guard, Some(before), next)
            .unwrap(),
        Swap::Moved
    );
    drop(guard);

    assert_eq!(show(), initial);
    assert_eq!(
        fs::metadata(&path).unwrap().ino(),
        root.metadata().unwrap().ino()
    );

    let relation = schema.dependency_relation();
    for (from, peer) in [(id, peer), (peer, id)] {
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
    let refreshed = show();
    assert!(
        matches!(&refreshed.rule_conflicts[..], [RuleConflict::Cycle { relation: cycle, .. }] if cycle == relation)
    );
    assert_ne!(
        fs::metadata(path).unwrap().ino(),
        root.metadata().unwrap().ino()
    );
    fs::remove_dir_all(cache).unwrap();
    assert_eq!(show(), refreshed);
}

#[test]
fn a_proposed_task_summary_includes_its_author_and_disambiguates_parent_and_peers() {
    let (_repo, store) = initialized_store();
    let schema = Schema::format_1();
    let project = project(&store, "APP");
    let blocker = task(&store, &schema, project);
    let encoded = blocker.to_string();
    let prefix = &encoded[..4];
    let digit = if encoded.as_bytes()[4] == b'0' {
        '1'
    } else {
        '0'
    };
    let proposed_prefix = format!("{prefix}{digit}");
    let proposed_id = format!("{proposed_prefix:0<52}").parse().unwrap();
    let view = PinnedBoard::read(
        &store,
        &schema,
        |_| {},
        |_| {},
        |board| {
            let mut proposed = board.task_with_body(blocker)?.unwrap();
            proposed.id = proposed_id;
            proposed.legacy_keys = Some(vec![format!("APP-{}", &encoded[..5])]);
            proposed.placement.parent = Some(blocker);
            proposed
                .relations
                .insert(schema.blocker_relation().clone(), [blocker].into());
            let author = EntityId::from_bytes([1; 32]);
            let author_names = trail_identity_labels::IdentityNames {
                name: "Staged Author",
                aliases: Vec::new(),
            };
            proposed.reporter = author;
            board.proposed_task_summary(&proposed, Some((author, author_names)))
        },
    )
    .unwrap();

    assert_eq!(view.reporter.name.as_deref(), Some("Staged Author"));
    assert_eq!(view.id, proposed_id);
    assert_eq!(view.key, format!("APP-{proposed_prefix}"));
    let parent = view.parent.unwrap();
    assert_eq!(parent.id, blocker);
    assert_eq!(parent.full(), format!("APP-{}", &encoded[..6]));
    assert_eq!(view.relations[schema.blocker_relation()], [parent]);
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

    let shown = PinnedBoard::read(
        &store,
        &schema,
        |_| {},
        |_| {},
        |board| board.task_view(&schema, &subject.to_string().parse().unwrap()),
    )
    .unwrap();
    let peers: Vec<_> = shown.summary.relations[&blocked_by]
        .iter()
        .map(|peer| peer.id)
        .collect();
    assert_eq!(peers, [first, last]);
    assert_eq!(shown.summary.relations.len(), 1);
}
