#![allow(clippy::unwrap_used)]

use trail_backend_gix::CommitMeta;
use trail_testkit::GixFixture;

use super::*;

const META: CommitMeta<'static> = CommitMeta {
    name: "Cache test",
    email: "cache@test.example",
    seconds: 0,
    message: "Create the fixture",
};

fn store(repo: &GixFixture) -> Store {
    Store::init(repo.open(), &META, |_| {}).unwrap()
}

fn no_wait(progress: &dyn Display) {
    panic!("a current read tried to acquire the lock: {progress}");
}

fn no_warning(warning: &Warning) {
    panic!("{warning:?}");
}

#[test]
fn a_current_cache_reads_the_pinned_tip_without_taking_the_writer_lock() {
    let repo = GixFixture::new();
    let store = store(&repo);
    let schema = Schema::format_1();
    let lock = store.lock(no_wait).unwrap();
    Cache::rebuild(&lock, &schema, no_warning).unwrap();
    let expected = lock.head().unwrap();

    let actual = PinnedBoard::read(&store, &schema, no_wait, no_warning, |board| {
        Ok((board.tip(), board.cache.tree()))
    })
    .unwrap();

    assert_eq!(actual, (expected.tip(), expected.tree()));
}

#[test]
fn a_cache_miss_publishes_the_checked_root_before_the_query() {
    let repo = GixFixture::new();
    let store = store(&repo);
    let schema = Schema::format_1();
    let head = store.head().unwrap();
    assert!(Cache::open(&head, &schema).is_none());

    let actual = PinnedBoard::read(&store, &schema, no_wait, no_warning, |board| {
        assert!(Cache::open(&head, &schema).is_some());
        Ok(board.cache.tree())
    })
    .unwrap();

    assert_eq!(actual, head.tree());
}

#[test]
fn a_doubtful_read_gets_exactly_one_retry() {
    let repo = GixFixture::new();
    let store = store(&repo);
    let schema = Schema::format_1();
    let mut calls = 0;

    let result = PinnedBoard::read(&store, &schema, no_wait, no_warning, |_| {
        calls += 1;
        Err::<(), _>(trail_cache::Doubt.into())
    });

    assert_eq!(calls, 2);
    assert!(matches!(result, Err(Error::CacheDoubt(_))));
}

#[test]
fn a_miss_reuses_a_cache_saved_while_the_reader_waits() {
    use std::{cell::RefCell, fs::File, os::unix::fs::MetadataExt};

    let repo = GixFixture::new();
    let store = store(&repo);
    let schema = Schema::format_1();
    let writer = RefCell::new(Some(store.lock(no_wait).unwrap()));
    let root = store.head().unwrap().cache_dir().join("root");
    let saved = RefCell::new(None);

    PinnedBoard::read(
        &store,
        &schema,
        |_| {
            if let Some(lock) = writer.borrow_mut().take() {
                Cache::rebuild(&lock, &schema, no_warning).unwrap();
                saved.replace(Some(File::open(&root).unwrap()));
            }
        },
        no_warning,
        |_| Ok(()),
    )
    .unwrap();

    let saved_ino = saved.into_inner().unwrap().metadata().unwrap().ino();
    assert_eq!(std::fs::metadata(root).unwrap().ino(), saved_ino);
}

#[test]
fn an_error_other_than_doubt_is_not_retried() {
    let repo = GixFixture::new();
    let store = store(&repo);
    let schema = Schema::format_1();
    let mut calls = 0;

    let result = PinnedBoard::read(&store, &schema, no_wait, no_warning, |_| {
        calls += 1;
        Err::<(), _>(trail_keys::ResolveError::NotFound("APP-missing".into()).into())
    });

    assert_eq!(calls, 1);
    assert!(matches!(result, Err(Error::Resolve(_))));
}

#[test]
fn a_damaged_body_is_rebuilt_without_publishing_a_partial_result() {
    let repo = GixFixture::new();
    let store = store(&repo);
    let schema = Schema::format_1();
    let id = add_project(&repo);
    PinnedBoard::read(&store, &schema, no_wait, no_warning, |_| Ok(())).unwrap();
    let path = store.head().unwrap().cache_dir().join("bodies");
    let mut bytes = std::fs::read(&path).unwrap();
    let last = bytes.last_mut().unwrap();
    *last ^= 1;
    std::fs::write(path, bytes).unwrap();
    let mut calls = 0;

    let body = PinnedBoard::read(&store, &schema, no_wait, no_warning, |board| {
        calls += 1;
        Ok(board.cache.body(id)?)
    })
    .unwrap();

    assert_eq!(calls, 2);
    assert_eq!(body.as_deref(), Some("Details"));
}

#[test]
fn a_stale_cache_follows_a_ref_move_in_both_directions() {
    use trail_backend_gix::Swap;

    let repo = GixFixture::new();
    let store = store(&repo);
    let schema = Schema::format_1();
    let base = store.tip().unwrap();
    PinnedBoard::read(&store, &schema, no_wait, no_warning, |_| Ok(())).unwrap();
    let id = add_project(&repo);
    let read = || {
        PinnedBoard::read(&store, &schema, no_wait, no_warning, |board| {
            assert_eq!(board.head.tree(), board.cache.tree());
            Ok(board.cache.body(id)?)
        })
    };
    assert_eq!(read().unwrap().as_deref(), Some("Details"));
    let later = store.tip().unwrap();
    let git = repo.open();
    {
        let guard = git.lock(no_wait).unwrap();
        assert_eq!(
            git.compare_and_swap(&guard, Some(later), base).unwrap(),
            Swap::Moved
        );
    }

    assert_eq!(read().unwrap(), None);
}

fn add_project(repo: &GixFixture) -> trail_id::EntityId {
    let create = trail_op::Record::parse(br#"{"author":"0000000000000000000000000000000000000000000000000000","lamport":1,"nonce":"00000000000000000000000000","op":"create","payload":{"body":"Details","fields":{"key":"APP","name":"App"}},"source":"command","ts":1,"type":"project","v":1}"#).unwrap();
    let entity = create.entity();
    trail_testkit::append_records(|| repo.open(), &[create]);
    entity
}

#[test]
fn the_adapter_resolves_a_task_by_full_id_short_prefix_and_legacy_key() {
    let repo = GixFixture::new();
    let store = store(&repo);
    let schema = Schema::format_1();
    let project = add_project(&repo);
    let create = task_record(&schema, project, None, "Checked task", Some("OLD-1"));
    let id = create.entity();
    trail_testkit::append_records(|| repo.open(), &[create]);
    let text = id.to_string();
    let prefix = format!("APP-{}", &text[..4]);

    let resolved = PinnedBoard::read(&store, &schema, no_wait, no_warning, |board| {
        [text.as_str(), prefix.as_str(), "OLD-1"]
            .into_iter()
            .map(|text| board.resolve_task(&text.parse().unwrap()))
            .collect::<Result<Vec<_>, _>>()
    })
    .unwrap();

    assert_eq!(resolved, [id, id, id]);
}

fn task_record(
    schema: &Schema,
    project: trail_id::EntityId,
    parent: Option<trail_id::EntityId>,
    title: &str,
    legacy: Option<&str>,
) -> trail_op::Record {
    use trail_id::EntityId;
    use trail_op::{Author, EntityType, OpKind, Operation, OperationData, Origin, Subject};
    use trail_task::{Draft, Parent};

    let parent_kind = schema.parse_task_kind("task").unwrap();
    let draft = Draft {
        title: title.parse().unwrap(),
        kind: parent.map(|_| schema.parse_task_kind("subtask").unwrap()),
        priority: None,
        body: Some("Body".parse().unwrap()),
    };
    let parent = parent.map(|id| Parent {
        id,
        project,
        kind: &parent_kind,
    });
    let author = EntityId::from_bytes([2; 32]);
    let mut payload = draft.create(schema, project, parent, author).unwrap();
    if let Some(legacy) = legacy {
        payload.fields.insert(
            trail_schema::fields::LEGACY_KEYS,
            trail_jcs::Value::Array(vec![trail_jcs::Value::String(legacy.to_owned())]),
        );
    }
    Operation::new(
        EntityType::Task,
        OpKind::Create,
        Subject::Create,
        Origin::Command {
            nonce: "00000000000000000000000000".parse().unwrap(),
            author: Author::Identity(author),
        },
        OperationData {
            lamport: 1_u64.try_into().unwrap(),
            resolves: Default::default(),
            ts: 1_u64.try_into().unwrap(),
            payload: trail_payload::encode_create(payload).unwrap(),
        },
    )
    .unwrap()
    .encode()
    .unwrap()
}

#[test]
fn tasks_in_different_projects_with_the_same_key_share_the_prefix_range() {
    use std::collections::BTreeMap;

    let repo = GixFixture::new();
    let store = store(&repo);
    let schema = Schema::format_1();
    let first = add_project(&repo);
    let project = trail_op::Record::parse(br#"{"author":"0000000000000000000000000000000000000000000000000000","lamport":1,"nonce":"00000000000000000000000000","op":"create","payload":{"fields":{"key":"APP","name":"A second project"}},"source":"command","ts":1,"type":"project","v":1}"#).unwrap();
    let second = project.entity();
    trail_testkit::append_records(|| repo.open(), &[project]);
    let mut seen = BTreeMap::new();
    let (prefix, [a, b]) = (0..8192)
        .find_map(|salt| {
            let project = if salt % 2 == 0 { first } else { second };
            let record = task_record(&schema, project, None, &format!("Task {salt}"), None);
            let prefix = record.entity().to_string()[..4].to_owned();
            if let Some(previous) = seen.remove(&(prefix.clone(), project != first)) {
                Some((prefix, [previous, record]))
            } else {
                seen.insert((prefix, project == first), record);
                None
            }
        })
        .unwrap();
    let mut ids = [a.entity(), b.entity()];
    ids.sort_unstable();
    trail_testkit::append_records(|| repo.open(), &[a]);
    trail_testkit::append_records(|| repo.open(), &[b]);
    let qualified = format!("APP-{prefix}");

    let named = PinnedBoard::read(&store, &schema, no_wait, no_warning, |board| {
        assert!(matches!(
            board.project_id(&"APP".parse().unwrap()),
            Err(Error::AmbiguousProject(_))
        ));
        let reference = qualified.parse().unwrap();
        assert!(matches!(board.resolve_task(&reference),
            Err(Error::Resolve(trail_keys::ResolveError::Ambiguous { candidates, .. }))
            if candidates == ids));
        ids.into_iter()
            .map(|id| board.task_key(id))
            .collect::<Result<Vec<_>, _>>()
    })
    .unwrap();

    assert!(
        named
            .iter()
            .flatten()
            .all(|key| key.starts_with(&qualified) && key.len() > qualified.len())
    );
    assert_ne!(named[0], named[1]);
}

#[test]
fn rules_read_only_the_selected_row_and_sorted_inbound_edges() {
    use trail_id::EntityId;
    use trail_op::{Author, EntityType, OpKind, Operation, OperationData, Origin, Subject};
    use trail_rules::{Edge, Query};

    let repo = GixFixture::new();
    let store = store(&repo);
    let schema = Schema::format_1();
    let project = add_project(&repo);
    let parent = task_record(&schema, project, None, "Parent", None);
    let target = parent.entity();
    trail_testkit::append_records(|| repo.open(), &[parent]);
    let child = task_record(&schema, project, Some(target), "Child", None);
    let source = child.entity();
    let relation = schema.parse_relation_type("blocked_by").unwrap();
    let link = Operation::new(
        EntityType::Task,
        OpKind::AddRelation,
        Subject::Change(source),
        Origin::Command {
            nonce: "00000000000000000000000000".parse().unwrap(),
            author: Author::Identity(EntityId::from_bytes([2; 32])),
        },
        OperationData {
            lamport: 2_u64.try_into().unwrap(),
            resolves: Default::default(),
            ts: 2_u64.try_into().unwrap(),
            payload: trail_payload::encode_relation(trail_payload::Relation {
                relation: relation.clone(),
                peer: target,
            })
            .unwrap(),
        },
    )
    .unwrap()
    .encode()
    .unwrap();
    trail_testkit::append_records(|| repo.open(), &[child, link]);
    PinnedBoard::read(&store, &schema, no_wait, no_warning, |_| Ok(())).unwrap();
    let path = store.head().unwrap().cache_dir().join("bodies");
    let mut bytes = std::fs::read(&path).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    std::fs::write(path, bytes).unwrap();

    let mut calls = 0;
    PinnedBoard::read(&store, &schema, no_wait, no_warning, |board| {
        calls += 1;
        let row = Query::row(board, source)?.unwrap();
        assert_eq!(row.parent, Some(target));
        assert_eq!(
            row.relations[&relation],
            std::collections::BTreeSet::from([target])
        );
        assert_eq!(board.edges_in(target, Edge::Parent)?, [source]);
        assert_eq!(board.edges_in(target, Edge::Relation(&relation))?, [source]);
        assert_eq!(board.project_id(&"APP".parse().unwrap())?, project);
        Ok(())
    })
    .unwrap();
    assert_eq!(calls, 1);
}

#[test]
fn a_full_id_is_used_when_the_tasks_project_is_missing() {
    let repo = GixFixture::new();
    let store = store(&repo);
    let schema = Schema::format_1();
    let missing = trail_id::EntityId::from_bytes([1; 32]);
    let task = task_record(&schema, missing, None, "Orphan", None);
    let id = task.entity();
    trail_testkit::append_records(|| repo.open(), &[task]);

    let key = PinnedBoard::read(&store, &schema, no_wait, no_warning, |board| {
        let too_long = format!("APP-{:0<53}", "").parse().unwrap();
        assert!(matches!(
            board.resolve_task(&too_long),
            Err(Error::Resolve(trail_keys::ResolveError::NotFound(_)))
        ));
        board.task_key(id)
    })
    .unwrap();

    assert_eq!(key, Some(id.to_string()));
}

#[test]
fn another_tasks_legacy_claim_lengthens_a_key_but_its_own_claim_does_not() {
    use trail_id::EntityId;
    use trail_op::{Author, EntityType, OpKind, Operation, OperationData, Origin, Subject};

    for own_claim in [false, true] {
        let repo = GixFixture::new();
        let store = store(&repo);
        let schema = Schema::format_1();
        let project = add_project(&repo);
        let a = task_record(&schema, project, None, "The task", None);
        let id = a.entity();
        let encoded = id.to_string();
        let candidate = format!("APP-{}", &encoded[..4]);
        trail_testkit::append_records(|| repo.open(), &[a]);
        let claim = if own_claim {
            let assignment = Operation::new(
                EntityType::Task,
                OpKind::SetField,
                Subject::Change(id),
                Origin::Command {
                    nonce: "00000000000000000000000000".parse().unwrap(),
                    author: Author::Identity(EntityId::from_bytes([2; 32])),
                },
                OperationData {
                    lamport: 2_u64.try_into().unwrap(),
                    resolves: Default::default(),
                    ts: 2_u64.try_into().unwrap(),
                    payload: trail_payload::encode_set_field(
                        trail_schema::fields::LEGACY_KEYS,
                        trail_jcs::Value::Array(vec![trail_jcs::Value::String(candidate.clone())]),
                    )
                    .unwrap(),
                },
            )
            .unwrap()
            .encode()
            .unwrap();
            trail_testkit::append_records(|| repo.open(), &[assignment]);
            id
        } else {
            let other = task_record(&schema, project, None, "The claimant", Some(&candidate));
            let other_id = other.entity();
            trail_testkit::append_records(|| repo.open(), &[other]);
            other_id
        };

        let key = PinnedBoard::read(&store, &schema, no_wait, no_warning, |board| {
            assert_eq!(board.resolve_task(&candidate.parse().unwrap())?, claim);
            board.display_key_for(id, project)
        })
        .unwrap();

        let wanted = if own_claim {
            candidate
        } else {
            format!("APP-{}", &encoded[..5])
        };
        assert_eq!(key, wanted);
    }
}

#[test]
fn a_cached_task_view_combines_its_body_labels_and_missing_reference_warnings() {
    let repo = GixFixture::new();
    let store = store(&repo);
    let schema = Schema::format_1();
    let project = add_project(&repo);
    let create = task_record(&schema, project, None, "Checked task", Some("OLD-1"));
    let id = create.entity();
    trail_testkit::append_records(|| repo.open(), &[create]);
    let reference = "OLD-1".parse().unwrap();

    let shown = PinnedBoard::read(&store, &schema, no_wait, no_warning, |board| {
        board.task_view(&reference)
    })
    .unwrap();

    assert_eq!(shown.summary.id, id);
    assert_eq!(shown.summary.title.as_str(), "Checked task");
    assert_eq!(shown.summary.project.name.as_deref(), Some("APP"));
    assert_eq!(shown.summary.body, "Body");
    assert!(shown.summary.key.starts_with("APP-"));
    assert!(shown.rule_conflicts.iter().any(|conflict| {
        matches!(
            conflict,
            crate::RuleConflict::MissingReference {
                reference: crate::Reference::Reporter,
                ..
            }
        )
    }));
}

#[test]
fn an_unpublished_task_summary_can_name_its_staged_author() {
    use trail_identity_labels::IdentityNames;
    use trail_op::OrderedRecords;

    let repo = GixFixture::new();
    let store = store(&repo);
    let schema = Schema::format_1();
    let project = add_project(&repo);
    let create = task_record(&schema, project, None, "Not published", None);
    let id = create.entity();
    let task = trail_entity::task(&schema, id, OrderedRecords::new([create]).unwrap())
        .unwrap()
        .entity;

    let proposed = PinnedBoard::read(&store, &schema, no_wait, no_warning, |board| {
        assert!(board.task(id)?.is_none());
        board.proposed_task_summary(
            &task,
            Some((
                task.reporter,
                IdentityNames {
                    name: "New author",
                    aliases: Vec::new(),
                },
            )),
        )
    })
    .unwrap();

    assert_eq!(proposed.id, id);
    assert!(proposed.key.starts_with("APP-"));
    assert_eq!(proposed.reporter.name.as_deref(), Some("New author"));
}
