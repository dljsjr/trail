#![allow(clippy::unwrap_used)]

use trail_backend_gix::CommitMeta;
use trail_jcs::Value;
use trail_op::{
    Author, CanonicalObject, OpKind, Operation, OperationData, Origin, Record, Subject,
};
use trail_payload::{Relation, encode_create, encode_relation, encode_set_field};
use trail_store::Store;
use trail_task::{Draft, Parent};
use trail_testkit::{GixFixture, append_records};

use super::*;

mod property;

const META: CommitMeta<'static> = CommitMeta {
    name: "Cache Test",
    email: "cache@test.example",
    seconds: 0,
    message: "Build cache fixture",
};

fn project() -> Record {
    Record::parse(br#"{"author":"0000000000000000000000000000000000000000000000000000","lamport":1,"nonce":"00000000000000000000000000","op":"create","payload":{"body":"Project body","fields":{"key":"APP","name":"Application"}},"source":"command","ts":1,"type":"project","v":1}"#).unwrap()
}

fn task(schema: &Schema, title: &str, parent: Option<EntityId>) -> Record {
    let project = EntityId::from_bytes([1; 32]);
    let parent_kind = schema.parse_task_kind("TASK").unwrap();
    let parent = parent.map(|id| Parent {
        id,
        project,
        kind: &parent_kind,
    });
    let draft = Draft {
        title: title.parse().unwrap(),
        kind: parent
            .as_ref()
            .map(|_| schema.parse_task_kind("SUBTASK").unwrap()),
        priority: None,
        body: Some("Initial body".parse().unwrap()),
    };
    change(
        Subject::Create,
        OpKind::Create,
        1,
        encode_create(
            draft
                .create(schema, project, parent, EntityId::from_bytes([2; 32]))
                .unwrap(),
        )
        .unwrap(),
    )
}

fn change(subject: Subject, kind: OpKind, lamport: u64, payload: CanonicalObject) -> Record {
    Operation::new(
        EntityType::Task,
        kind,
        subject,
        Origin::Command {
            nonce: "00000000000000000000000000".parse().unwrap(),
            author: Author::Identity(EntityId::from_bytes([2; 32])),
        },
        OperationData {
            lamport: lamport.try_into().unwrap(),
            resolves: Default::default(),
            ts: lamport.try_into().unwrap(),
            payload,
        },
    )
    .unwrap()
    .encode()
    .unwrap()
}

#[test]
fn a_rebuilt_cache_reopens_with_the_same_rows_and_bodies() {
    let schema = Schema::format_1();
    let repo = GixFixture::new();
    let store = Store::init(repo.open(), &META, |_| {}).unwrap();
    let create = project();
    let id = create.entity();
    append_records(|| repo.open(), &[create]);
    let lock = store.lock(|_| {}).unwrap();
    let head = store.head().unwrap();
    assert!(Cache::open(&head, &schema).is_none());

    let (_, built) = Cache::rebuild(&lock, &schema, |warning| panic!("{warning:?}")).unwrap();

    let reopened = Cache::open(&head, &schema).unwrap();
    assert!(built.row(id).unwrap().is_some());
    assert_eq!(reopened.row(id).unwrap(), built.row(id).unwrap());
    assert_eq!(reopened.body(id).unwrap().as_deref(), Some("Project body"));
}

#[test]
fn a_prefix_range_finds_the_same_ids_as_text_matching() {
    let schema = Schema::format_1();
    let repo = GixFixture::new();
    let store = Store::init(repo.open(), &META, |_| {}).unwrap();
    let create = project();
    let id = create.entity();
    append_records(|| repo.open(), &[create]);
    let lock = store.lock(|_| {}).unwrap();
    let (_, built) = Cache::rebuild(&lock, &schema, |warning| panic!("{warning:?}")).unwrap();
    let text = id.to_string();

    for len in 1..=text.len() {
        let prefix = text.get(..len).unwrap().parse().unwrap();
        assert_eq!(
            built
                .prefix(EntityType::Project, prefix)
                .collect::<Vec<_>>(),
            [id]
        );
    }
}

#[hegel::test(test_cases = 100)]
fn prefix_bounds_agree_with_text_matching_for_neighboring_ids(tc: hegel::TestCase) {
    use hegel::generators as gs;

    let raw: [u8; 32] = tc
        .draw(gs::binary().min_size(32).max_size(32))
        .try_into()
        .unwrap();
    let flip = tc.draw(gs::integers::<usize>().max_value(255));
    let id = EntityId::from_bytes(raw);
    let mut neighbor = raw;
    neighbor[flip / 8] ^= 1 << (7 - flip % 8);
    let neighbor = EntityId::from_bytes(neighbor);
    let reference = id.to_string();
    for length in 1..=reference.len() {
        let prefix = &reference[..length];
        let bounds: IdPrefix = prefix.parse().unwrap();
        let direct = IdPrefix::from_id(id, length);
        assert_eq!((direct.lower, direct.upper), (bounds.lower, bounds.upper));
        for candidate in [id, neighbor] {
            assert_eq!(
                bounds.lower <= candidate && candidate <= bounds.upper,
                candidate.to_string().starts_with(prefix),
                "candidate {candidate} against prefix {prefix}"
            );
        }
    }
}

#[test]
fn row_queries_do_not_read_the_bodies() {
    use std::{fs::OpenOptions, os::unix::fs::FileExt};

    let schema = Schema::format_1();
    let repo = GixFixture::new();
    let store = Store::init(repo.open(), &META, |_| {}).unwrap();
    let create = project();
    let id = create.entity();
    append_records(|| repo.open(), &[create]);
    let lock = store.lock(|_| {}).unwrap();
    let head = store.head().unwrap();
    let (_, built) = Cache::rebuild(&lock, &schema, |warning| panic!("{warning:?}")).unwrap();
    let path = head.cache_dir().join("bodies");
    let file = OpenOptions::new().write(true).open(path).unwrap();
    let end = file.metadata().unwrap().len();
    file.write_all_at(&[0], end - 1).unwrap();

    let disk = Cache::open(&head, &schema).unwrap();

    assert_eq!(
        disk.rows(EntityType::Project)
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap(),
        [built.row(id).unwrap().unwrap()]
    );
    assert_eq!(disk.ids(EntityType::Project).collect::<Vec<_>>(), [id]);
    assert!(disk.contains(EntityType::Project, id));
    assert!(!disk.contains(EntityType::Task, id));
    assert!(disk.body(id).is_err());
}

#[test]
fn inbound_edges_distinguish_links_to_parents_and_named_relations() {
    let schema = Schema::format_1();
    let repo = GixFixture::new();
    let store = Store::init(repo.open(), &META, |_| {}).unwrap();
    let parent = EntityId::from_bytes([5; 32]);
    let create = task(&schema, "Child", Some(parent));
    let source = create.entity();
    let relation = schema.parse_relation_type("blocked_by").unwrap();
    let add = change(
        Subject::Change(source),
        OpKind::AddRelation,
        2,
        encode_relation(Relation {
            relation: relation.clone(),
            peer: parent,
        })
        .unwrap(),
    );
    let legacy = change(
        Subject::Change(source),
        OpKind::SetField,
        3,
        encode_set_field(
            trail_schema::fields::LEGACY_KEYS,
            Value::Array(vec![Value::String("OLD-1".into())]),
        )
        .unwrap(),
    );
    let resolution = change(
        Subject::Change(source),
        OpKind::SetField,
        4,
        encode_set_field(
            trail_schema::fields::RESOLUTION,
            Value::String("WONTFIX".into()),
        )
        .unwrap(),
    );
    append_records(|| repo.open(), &[create, add, legacy, resolution]);
    let lock = store.lock(|_| {}).unwrap();
    let head = store.head().unwrap();
    Cache::rebuild(&lock, &schema, |warning| panic!("{warning:?}")).unwrap();

    let disk = Cache::open(&head, &schema).unwrap();

    assert_eq!(
        disk.edges_in(parent, EdgeKind::Parent).collect::<Vec<_>>(),
        [source]
    );
    assert_eq!(
        disk.edges_in(parent, EdgeKind::Relation(&relation))
            .collect::<Vec<_>>(),
        [source]
    );
    assert_eq!(
        disk.edges_in(source, EdgeKind::Relation(&relation)).count(),
        0
    );
    let stored = head
        .log_location(EntityType::Task, source)
        .unwrap()
        .unwrap()
        .read()
        .unwrap();
    let projected = Projected::read(&schema, EntityType::Task, stored).unwrap();
    assert_eq!(disk.row(source).unwrap().unwrap(), *projected.row());
}

fn project_cache() -> (GixFixture, Store, Schema, EntityId) {
    let schema = Schema::format_1();
    let repo = GixFixture::new();
    let store = Store::init(repo.open(), &META, |_| {}).unwrap();
    let create = project();
    let id = create.entity();
    append_records(|| repo.open(), &[create]);
    {
        let lock = store.lock(|_| {}).unwrap();
        Cache::rebuild(&lock, &schema, |warning| panic!("{warning:?}")).unwrap();
    }
    (repo, store, schema, id)
}

#[test]
fn damaged_headers_tables_and_extents_are_cache_misses() {
    type Mutation = (&'static str, fn(&mut Vec<u8>));
    let mutations: [Mutation; 5] = [
        ("root", |bytes| *bytes.last_mut().unwrap() ^= 1),
        ("root", |bytes| bytes["trail-cache-root 1\n".len()] ^= 1),
        ("ids", |bytes| *bytes.last_mut().unwrap() ^= 1),
        ("rows", |bytes| {
            bytes.pop();
        }),
        ("rows", |bytes| bytes["trail-cache-rows 1\n".len()] ^= 1),
    ];
    for (file, mutate) in mutations {
        let (_repo, store, schema, id) = project_cache();
        let head = store.head().unwrap();
        let path = head.cache_dir().join(file);
        let mut bytes = std::fs::read(&path).unwrap();
        mutate(&mut bytes);
        std::fs::write(&path, bytes).unwrap();

        assert!(
            Cache::open(&head, &schema).is_none(),
            "accepted changed {file}"
        );
        let lock = store.lock(|_| {}).unwrap();
        let (_, rebuilt) = Cache::rebuild(&lock, &schema, |warning| panic!("{warning:?}")).unwrap();
        assert!(rebuilt.row(id).unwrap().is_some());
        assert!(Cache::open(&head, &schema).is_some());
    }
}

#[test]
fn a_parseable_change_to_a_row_is_detected_when_the_row_is_read() {
    let (_repo, store, schema, id) = project_cache();
    let head = store.head().unwrap();
    let path = head.cache_dir().join("rows");
    let mut bytes = std::fs::read(&path).unwrap();
    let name = b"Application";
    let position = bytes
        .windows(name.len())
        .position(|bytes| bytes == name)
        .unwrap();
    *bytes.get_mut(position).unwrap() = b'X';
    std::fs::write(path, bytes).unwrap();

    let cache = Cache::open(&head, &schema).unwrap();

    assert!(cache.row(id).is_err());
}

#[test]
fn structurally_invalid_ids_are_rejected_even_with_matching_table_checksums() {
    for duplicate in [false, true] {
        let (_repo, store, schema, _) = project_cache();
        let head = store.head().unwrap();
        let dir = head.cache_dir();
        let root = Root::read(&dir).unwrap();
        let mut table = root.table(&dir, Table::Ids).unwrap();
        if duplicate {
            table.extend_from_within(..);
        } else {
            table[33..41].copy_from_slice(&u64::MAX.to_le_bytes());
        }
        let edges = root.table(&dir, Table::Edges).unwrap();
        let legacy = root.table(&dir, Table::Legacy).unwrap();
        files::publish_root(
            &dir,
            root.tree,
            root.generation,
            root.rows,
            root.bodies,
            [&table, &edges, &legacy],
        )
        .unwrap();

        assert!(Cache::open(&head, &schema).is_none());
    }
}

#[test]
fn a_valid_record_for_a_different_id_or_type_is_not_the_indexed_row() {
    for change_id in [false, true] {
        let (_repo, store, schema, id) = project_cache();
        let head = store.head().unwrap();
        let dir = head.cache_dir();
        let root = Root::read(&dir).unwrap();
        let live = Cache::open(&head, &schema).unwrap();
        let mut row = live.row(id).unwrap().unwrap();
        if change_id {
            row.id = EntityId::from_bytes([1; 32]);
        } else {
            row.data = crate::RowData::Identity(trail_entity::Identity {
                name: "Different kind".parse().unwrap(),
                email: None,
                aliases: Vec::new(),
            });
        }
        let mut data = Vec::new();
        let replacement = files::push(&mut data, &codec::encode(&row).unwrap());
        files::replace(&dir, StreamName::Rows, root.generation, &data).unwrap();
        let mut entry = *live.find(id).unwrap();
        entry.row = replacement;
        let mut ids = Pack::default();
        entry.write(&mut ids);
        let edges = root.table(&dir, Table::Edges).unwrap();
        let legacy = root.table(&dir, Table::Legacy).unwrap();
        files::publish_root(
            &dir,
            root.tree,
            root.generation,
            data.len() as u64,
            root.bodies,
            [&ids.0, &edges, &legacy],
        )
        .unwrap();

        assert!(Cache::open(&head, &schema).unwrap().row(id).is_err());
    }
}

#[test]
fn a_cache_for_another_root_is_not_current() {
    let (repo, store, schema, _) = project_cache();
    let old = store.head().unwrap();
    append_records(|| repo.open(), &[task(&schema, "New task", None)]);
    let new = store.head().unwrap();

    assert!(Cache::open(&old, &schema).is_some());
    assert!(Cache::open(&new, &schema).is_none());
}

#[test]
fn a_write_failure_warns_once_and_preserves_the_checked_view() {
    let (_repo, store, schema, id) = project_cache();
    let expected = Cache::open(&store.head().unwrap(), &schema)
        .unwrap()
        .row(id)
        .unwrap();
    let cache_dir = store.head().unwrap().cache_dir();
    std::fs::remove_dir_all(&cache_dir).unwrap();
    std::fs::write(&cache_dir, "not a directory").unwrap();
    let lock = store.lock(|_| {}).unwrap();
    let mut warnings = 0;

    let (_, rebuilt) = Cache::rebuild(&lock, &schema, |_| warnings += 1).unwrap();

    assert_eq!(warnings, 1);
    assert_eq!(rebuilt.row(id).unwrap(), expected);
    assert_eq!(rebuilt.body(id).unwrap().as_deref(), Some("Project body"));
}

#[test]
fn legacy_keys_keep_arbitrary_strings_and_all_tasks_that_claim_one() {
    let schema = Schema::format_1();
    let repo = GixFixture::new();
    let store = Store::init(repo.open(), &META, |_| {}).unwrap();
    let key = format!("OLD-{}", "é".repeat(128));
    let mut ids = Vec::new();
    for title in ["First", "Second"] {
        let create = task(&schema, title, None);
        let id = create.entity();
        let assignment = change(
            Subject::Change(id),
            OpKind::SetField,
            2,
            encode_set_field(
                trail_schema::fields::LEGACY_KEYS,
                Value::Array(
                    ["A0", "A1", "A2", "A3", "A\"x", &key]
                        .into_iter()
                        .map(|text| Value::String(text.to_owned()))
                        .collect(),
                ),
            )
            .unwrap(),
        );
        append_records(|| repo.open(), &[create, assignment]);
        ids.push(id);
    }
    ids.sort_unstable();
    let lock = store.lock(|_| {}).unwrap();
    Cache::rebuild(&lock, &schema, |warning| panic!("{warning:?}")).unwrap();

    let cache = Cache::open(&store.head().unwrap(), &schema).unwrap();

    assert_eq!(
        cache
            .legacy_key(&key)
            .collect::<Result<Vec<_>, _>>()
            .unwrap(),
        ids
    );
    assert_eq!(cache.legacy_key("OLD-").count(), 0);
    assert_eq!(
        cache
            .legacy_key("A\"x")
            .collect::<Result<Vec<_>, _>>()
            .unwrap(),
        ids
    );
}

#[test]
fn a_refresh_appends_to_the_published_extent_and_keeps_open_snapshots() {
    use std::{fs::OpenOptions, io::Write};
    use trail_payload::encode_set_body;

    let (repo, store, schema, project_id) = project_cache();
    let create = task(&schema, "Original", None);
    let id = create.entity();
    append_records(|| repo.open(), &[create]);
    {
        let lock = store.lock(|_| {}).unwrap();
        Cache::rebuild(&lock, &schema, |warning| panic!("{warning:?}")).unwrap();
    }
    let old_head = store.head().unwrap();
    let dir = old_head.cache_dir();
    let original_bytes = std::fs::read(dir.join("rows")).unwrap();
    let old = Cache::open(&old_head, &schema).unwrap();
    let stale_hint = Projected::read(
        &schema,
        EntityType::Task,
        old_head
            .log_location(EntityType::Task, id)
            .unwrap()
            .unwrap()
            .read()
            .unwrap(),
    )
    .unwrap();
    OpenOptions::new()
        .append(true)
        .open(dir.join("rows"))
        .unwrap()
        .write_all(b"unpublished")
        .unwrap();
    assert!(Cache::open(&old_head, &schema).is_some());
    append_records(
        || repo.open(),
        &[change(
            Subject::Change(id),
            OpKind::SetBody,
            2,
            encode_set_body("Changed\n".into()).unwrap(),
        )],
    );
    let head = store.head().unwrap();
    let lock = store.lock(|_| {}).unwrap();

    let (_, updated) = Cache::refresh(&lock, &schema, [stale_hint], |warning| {
        panic!("{warning:?}")
    })
    .unwrap();

    let reopened = Cache::open(&head, &schema).unwrap();
    assert_eq!(updated.tree(), head.tree());
    assert_eq!(updated.body(id).unwrap().as_deref(), Some("Changed\n"));
    assert_eq!(reopened.body(id).unwrap(), updated.body(id).unwrap());
    assert_eq!(
        reopened.row(project_id).unwrap(),
        old.row(project_id).unwrap()
    );
    assert_eq!(old.body(id).unwrap().as_deref(), Some("Initial body"));
    assert!(
        std::fs::read(dir.join("rows"))
            .unwrap()
            .starts_with(&original_bytes)
    );
}

#[test]
fn refresh_uses_an_exact_checked_hint_without_reopening_its_log() {
    let (repo, store, schema, _) = project_cache();
    let create = task(&schema, "Previously checked", None);
    let id = create.entity();
    append_records(|| repo.open(), &[create]);
    let head = store.head().unwrap();
    let location = head.log_location(EntityType::Task, id).unwrap().unwrap();
    let tree = location.object_id().to_string();
    let checked = Projected::read(&schema, EntityType::Task, location.read().unwrap()).unwrap();
    std::fs::remove_file(
        repo.path()
            .join("objects")
            .join(&tree[..2])
            .join(&tree[2..]),
    )
    .unwrap();
    let expected = checked.row().clone();
    let lock = store.lock(|_| {}).unwrap();

    let (_, cache) =
        Cache::refresh(&lock, &schema, [checked], |warning| panic!("{warning:?}")).unwrap();

    assert_eq!(cache.row(id).unwrap().unwrap(), expected);
}

#[test]
fn a_damaged_new_log_cannot_publish_the_target_root() {
    let (repo, store, schema, _) = project_cache();
    let original = store.head().unwrap();
    let invalid = Record::parse(br#"{"author":"0000000000000000000000000000000000000000000000000000","lamport":1,"nonce":"00000000000000000000000000","op":"create","payload":{"fields":{}},"source":"command","ts":1,"type":"project","v":1}"#).unwrap();
    append_records(|| repo.open(), &[invalid]);
    let target = store.head().unwrap();
    let lock = store.lock(|_| {}).unwrap();

    let result = Cache::refresh(&lock, &schema, [], |warning| panic!("{warning:?}"));

    assert!(matches!(result, Err(Error::Projection(_))));
    assert!(Cache::open(&target, &schema).is_none());
    assert!(Cache::open(&original, &schema).is_some());
}

#[test]
fn compaction_copies_live_records_without_reopening_unchanged_git_logs() {
    use trail_payload::encode_set_body;

    let (repo, store, schema, project_id) = project_cache();
    let create = task(&schema, "Body changes", None);
    let id = create.entity();
    let set_body = |lamport, body| {
        change(
            Subject::Change(id),
            OpKind::SetBody,
            lamport,
            encode_set_body(body).unwrap(),
        )
    };
    let large = "x".repeat(100_000);
    append_records(|| repo.open(), &[create, set_body(2, large.clone())]);
    let old_head = store.head().unwrap();
    {
        let lock = store.lock(|_| {}).unwrap();
        Cache::rebuild(&lock, &schema, |warning| panic!("{warning:?}")).unwrap();
    }
    let old = Cache::open(&old_head, &schema).unwrap();
    let project_tree = old_head
        .log_location(EntityType::Project, project_id)
        .unwrap()
        .unwrap()
        .object_id()
        .to_string();
    append_records(|| repo.open(), &[set_body(3, String::new())]);
    std::fs::remove_file(
        repo.path()
            .join("objects")
            .join(&project_tree[..2])
            .join(&project_tree[2..]),
    )
    .unwrap();
    let lock = store.lock(|_| {}).unwrap();

    let (_, current) = Cache::refresh(&lock, &schema, [], |warning| panic!("{warning:?}")).unwrap();

    let head = store.head().unwrap();
    let disk = Cache::open(&head, &schema).unwrap();
    assert_ne!(disk.generation, old.generation);
    assert!(head.cache_dir().join("bodies").metadata().unwrap().len() < 1024);
    assert_eq!(old.body(id).unwrap().as_deref(), Some(large.as_str()));
    assert_eq!(disk.body(id).unwrap().as_deref(), Some(""));
    assert_eq!(disk.row(project_id).unwrap(), old.row(project_id).unwrap());
    assert_eq!(disk.row(id).unwrap(), current.row(id).unwrap());
}

#[test]
fn refresh_rebuilds_when_git_no_longer_holds_the_cached_root() {
    let (_repo, store, schema, id) = project_cache();
    let head = store.head().unwrap();
    let dir = head.cache_dir();
    let root = Root::read(&dir).unwrap();
    let ids = root.table(&dir, Table::Ids).unwrap();
    let edges = root.table(&dir, Table::Edges).unwrap();
    let legacy = root.table(&dir, Table::Legacy).unwrap();
    files::publish_root(
        &dir,
        [9; 20].into(),
        root.generation,
        root.rows,
        root.bodies,
        [&ids, &edges, &legacy],
    )
    .unwrap();
    let lock = store.lock(|_| {}).unwrap();

    let (_, current) = Cache::refresh(&lock, &schema, [], |warning| panic!("{warning:?}")).unwrap();

    assert_eq!(current.tree(), head.tree());
    assert_eq!(current.body(id).unwrap().as_deref(), Some("Project body"));
    assert_eq!(
        Cache::open(&head, &schema).unwrap().row(id).unwrap(),
        current.row(id).unwrap()
    );
}

#[test]
fn a_failed_append_warns_once_but_keeps_the_old_and_new_records_readable() {
    use std::{
        fs::{OpenOptions, Permissions},
        os::unix::fs::PermissionsExt,
    };

    let (repo, store, schema, project_id) = project_cache();
    let original = store.head().unwrap();
    let old = Cache::open(&original, &schema).unwrap();
    let path = original.cache_dir().join("rows");
    std::fs::set_permissions(&path, Permissions::from_mode(0o444)).unwrap();
    if OpenOptions::new().write(true).open(&path).is_ok() {
        // A privileged runner can write to this read-only file.
        return;
    }
    let create = task(&schema, "New task", None);
    let id = create.entity();
    append_records(|| repo.open(), &[create]);
    let target = store.head().unwrap();
    let lock = store.lock(|_| {}).unwrap();
    let mut warnings = 0;

    let (_, current) = Cache::refresh(&lock, &schema, [], |_| warnings += 1).unwrap();

    assert_eq!(warnings, 1);
    assert_eq!(current.tree(), target.tree());
    assert_eq!(
        current.row(project_id).unwrap(),
        old.row(project_id).unwrap()
    );
    assert!(current.row(id).unwrap().is_some());
    assert_eq!(current.body(id).unwrap().as_deref(), Some("Initial body"));
    assert!(Cache::open(&target, &schema).is_none());
    assert!(Cache::open(&original, &schema).is_some());
}

#[test]
fn a_doubtful_live_record_found_during_compaction_forces_a_rebuild() {
    use trail_payload::encode_set_body;

    let (repo, store, schema, project_id) = project_cache();
    let create = task(&schema, "Temporary large body", None);
    let id = create.entity();
    let set_body = |lamport, body| {
        change(
            Subject::Change(id),
            OpKind::SetBody,
            lamport,
            encode_set_body(body).unwrap(),
        )
    };
    append_records(|| repo.open(), &[create, set_body(2, "a".repeat(100_000))]);
    let old = store.head().unwrap();
    {
        let lock = store.lock(|_| {}).unwrap();
        Cache::rebuild(&lock, &schema, |warning| panic!("{warning:?}")).unwrap();
    }
    let path = old.cache_dir().join("rows");
    let mut data = std::fs::read(&path).unwrap();
    let field = b"Application";
    let index = data
        .windows(field.len())
        .position(|bytes| bytes == field)
        .unwrap();
    data[index] = b'X';
    std::fs::write(path, data).unwrap();
    assert!(Cache::open(&old, &schema).unwrap().row(project_id).is_err());
    append_records(|| repo.open(), &[set_body(3, "New body".into())]);
    let lock = store.lock(|_| {}).unwrap();

    let (_, rebuilt) = Cache::refresh(&lock, &schema, [], |warning| panic!("{warning:?}")).unwrap();

    let fresh = Cache::open(&store.head().unwrap(), &schema).unwrap();
    assert_eq!(
        fresh.row(project_id).unwrap(),
        rebuilt.row(project_id).unwrap()
    );
    assert_eq!(fresh.body(id).unwrap().as_deref(), Some("New body"));
}

#[test]
fn a_few_dead_records_do_not_trigger_compaction() {
    use trail_payload::encode_set_body;

    let (repo, store, schema, _) = project_cache();
    let create = task(&schema, "Small churn", None);
    let id = create.entity();
    let set_body = |time, body| {
        change(
            Subject::Change(id),
            OpKind::SetBody,
            time,
            encode_set_body(body).unwrap(),
        )
    };
    append_records(|| repo.open(), &[create, set_body(2, "x".repeat(4_096))]);
    let dir = store.head().unwrap().cache_dir();
    {
        let lock = store.lock(|_| {}).unwrap();
        Cache::rebuild(&lock, &schema, |warning| panic!("{warning:?}")).unwrap();
    }
    let files = ["rows", "bodies"].map(|name| dir.join(name));
    let before = files.each_ref().map(|file| std::fs::read(file).unwrap());
    append_records(|| repo.open(), &[set_body(3, String::new())]);
    let lock = store.lock(|_| {}).unwrap();

    Cache::refresh(&lock, &schema, [], |warning| panic!("{warning:?}")).unwrap();

    for (path, committed) in files.into_iter().zip(before) {
        assert!(std::fs::read(path).unwrap().starts_with(&committed));
    }
}
