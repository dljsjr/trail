use std::collections::{BTreeMap, BTreeSet};

use hegel::{TestCase, generators as gs};
use trail_backend_gix::Swap;
use trail_payload::{Conflict, ConflictPart, encode_concurrent_conflict, encode_set_body};

use super::*;

const KEY: &str = "OLD-1";

#[hegel::test(test_cases = 16)]
fn repeated_refreshes_match_full_rebuilds_and_direct_projections(tc: TestCase) {
    let random_steps = tc.draw(
        gs::vecs(hegel::tuples!(
            gs::integers::<usize>().max_value(5),
            gs::integers::<usize>().max_value(5),
            gs::booleans(),
        ))
        .max_size(10),
    );
    let (repo, store, schema, project_id) = project_cache();
    let (tips, [a, b, c]) = history(&repo, &store, &schema);
    let all = [project_id, a, b, c];
    let mut expected = Vec::new();
    for &tip in &tips {
        pin(&repo, &store, tip);
        let rows = projections(&store, &schema, tip);
        let tree = store.head().unwrap().tree();
        let lock = store.lock(|_| {}).unwrap();
        let (_, rebuilt) = Cache::rebuild(&lock, &schema, fail_on_warning).unwrap();
        verify(&rebuilt, &schema, tree, &rows, &all);
        expected.push((tree, rows));
    }
    std::fs::remove_dir_all(store.head().unwrap().cache_dir()).unwrap();

    // The first pair guarantees a compacting update; the remaining steps pick
    // arbitrary forward or backward moves, with exact, stale, or absent hints.
    for (target, hint_source, like_join) in
        [(3, 3, true), (4, 1, false), (5, 1, false), (1, 5, false)]
            .into_iter()
            .chain(random_steps)
    {
        pin(&repo, &store, tips[target]);
        let mut hints = projections(&store, &schema, tips[hint_source]);
        if !like_join {
            hints.remove(&b);
        }
        let lock = store.lock(|_| {}).unwrap();
        let (_, refreshed) =
            Cache::refresh(&lock, &schema, hints.into_values(), fail_on_warning).unwrap();
        let (tree, rows) = &expected[target];
        verify(&refreshed, &schema, *tree, rows, &all);
        let disk = Cache::open(&store.head().unwrap(), &schema).unwrap();
        verify(&disk, &schema, *tree, rows, &all);
    }
}

fn fail_on_warning(warning: &Warning) {
    panic!("{warning:?}");
}

fn projections(store: &Store, schema: &Schema, tip: ObjectId) -> BTreeMap<EntityId, Projected> {
    let snapshot = store.snapshot_at(tip).unwrap();
    EntityType::ALL
        .into_iter()
        .flat_map(|ty| {
            snapshot
                .logs(ty)
                .unwrap()
                .into_iter()
                .map(move |log| (log.entity(), Projected::read(schema, ty, log).unwrap()))
        })
        .collect()
}

fn verify(
    cache: &Cache<'_>,
    schema: &Schema,
    tree: ObjectId,
    rows: &BTreeMap<EntityId, Projected>,
    known: &[EntityId],
) {
    assert_eq!(cache.tree(), tree);
    for kind in EntityType::ALL {
        assert_eq!(
            cache
                .rows(kind)
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap(),
            rows.values()
                .map(Projected::row)
                .filter(|row| row.kind() == kind)
                .cloned()
                .collect::<Vec<_>>()
        );
        let ids: Vec<_> = rows
            .iter()
            .filter(|(_, value)| value.row().kind() == kind)
            .map(|(&id, _)| id)
            .collect();
        assert_eq!(cache.ids(kind).collect::<Vec<_>>(), ids);
        for &id in known {
            assert_eq!(cache.contains(kind, id), ids.contains(&id));
            let full = id.to_string();
            let prefix = &full[..4];
            let wanted: Vec<_> = ids
                .iter()
                .copied()
                .filter(|id| id.to_string().starts_with(prefix))
                .collect();
            assert_eq!(
                cache
                    .prefix(kind, prefix.parse().unwrap())
                    .collect::<Vec<_>>(),
                wanted
            );
        }
    }
    let tasks: Vec<_> = rows
        .iter()
        .filter_map(|(&id, value)| match &value.row().data {
            RowData::Task(row) => Some((id, row.as_ref())),
            RowData::Project(_) | RowData::Identity(_) => None,
        })
        .collect();
    let legacy: Vec<_> = tasks
        .iter()
        .filter(|(_, task)| task.legacy_keys.iter().flatten().any(|key| key == KEY))
        .map(|&(id, _)| id)
        .collect();
    assert_eq!(
        cache
            .legacy_key(KEY)
            .collect::<Result<Vec<_>, _>>()
            .unwrap(),
        legacy
    );
    for &id in known {
        assert_eq!(
            cache.row(id).unwrap().as_ref(),
            rows.get(&id).map(Projected::row)
        );
        assert_eq!(
            cache.body(id).unwrap().as_deref(),
            rows.get(&id).and_then(Projected::body)
        );
        let parents: Vec<_> = tasks
            .iter()
            .filter(|(_, task)| task.placement.parent == Some(id))
            .map(|&(source, _)| source)
            .collect();
        assert_eq!(
            cache.edges_in(id, EdgeKind::Parent).collect::<Vec<_>>(),
            parents
        );
        for relation in schema.relation_types() {
            let sources: Vec<_> = tasks
                .iter()
                .filter(|(_, task)| {
                    task.relations
                        .get(relation)
                        .is_some_and(|peers| peers.contains(&id))
                })
                .map(|&(source, _)| source)
                .collect();
            assert_eq!(
                cache
                    .edges_in(id, EdgeKind::Relation(relation))
                    .collect::<Vec<_>>(),
                sources
            );
        }
    }
}

fn history(repo: &GixFixture, store: &Store, schema: &Schema) -> ([ObjectId; 6], [EntityId; 3]) {
    let base = store.tip().unwrap();
    let create_b = task(schema, "Parent", None);
    let b = create_b.entity();
    let create_a = task(schema, "Child", Some(b));
    let a = create_a.entity();
    let key = || {
        encode_set_field(
            trail_schema::fields::LEGACY_KEYS,
            Value::Array(vec![Value::String(KEY.into())]),
        )
        .unwrap()
    };
    let body = |lamport, body| {
        change(
            Subject::Change(a),
            OpKind::SetBody,
            lamport,
            encode_set_body(body).unwrap(),
        )
    };
    let legacy_a = change(Subject::Change(a), OpKind::SetField, 2, key());
    append_records(
        || repo.open(),
        &[create_a.clone(), legacy_a, body(3, "x".repeat(80_000))],
    );
    let child_alone = store.tip().unwrap();
    let legacy_b = change(Subject::Change(b), OpKind::SetField, 2, key());
    append_records(|| repo.open(), &[create_b.clone(), legacy_b.clone()]);
    let duplicate_key = store.tip().unwrap();

    let title = trail_schema::fields::TITLE;
    let setter = |text: &str| encode_set_field(title.clone(), Value::String(text.into())).unwrap();
    let ours = change(Subject::Change(a), OpKind::SetField, 4, setter("ours"));
    let theirs = change(Subject::Change(a), OpKind::SetField, 5, setter("theirs"));
    let observed = Operation::new(
        EntityType::Task,
        OpKind::Conflict,
        Subject::Change(a),
        Origin::Merge,
        OperationData {
            lamport: 6_u64.try_into().unwrap(),
            resolves: BTreeSet::new(),
            ts: 6_u64.try_into().unwrap(),
            payload: encode_concurrent_conflict(
                a,
                &Conflict {
                    parents: vec![ours.id(), theirs.id()],
                    base: create_a.id(),
                    part: ConflictPart::Field(title.clone()),
                },
            )
            .unwrap(),
        },
    )
    .unwrap()
    .encode()
    .unwrap();
    let relation = Relation {
        relation: schema.parse_relation_type("related").unwrap(),
        peer: b,
    };
    let related = |kind, time| {
        change(
            Subject::Change(a),
            kind,
            time,
            encode_relation(relation.clone()).unwrap(),
        )
    };
    append_records(
        || repo.open(),
        &[
            ours,
            theirs,
            observed.clone(),
            related(OpKind::AddRelation, 7),
        ],
    );
    let create_c = task(schema, "Second child", Some(b));
    let c = create_c.entity();
    let c_relation = change(
        Subject::Change(c),
        OpKind::AddRelation,
        2,
        encode_relation(relation.clone()).unwrap(),
    );
    append_records(|| repo.open(), &[create_c, c_relation]);
    let open_conflict = store.tip().unwrap();

    let resolved = Operation::new(
        EntityType::Task,
        OpKind::SetField,
        Subject::Change(a),
        Origin::Command {
            nonce: "00000000000000000000000000".parse().unwrap(),
            author: Author::Identity(EntityId::from_bytes([2; 32])),
        },
        OperationData {
            lamport: 8_u64.try_into().unwrap(),
            resolves: BTreeSet::from([observed.id()]),
            ts: 8_u64.try_into().unwrap(),
            payload: setter("chosen"),
        },
    )
    .unwrap()
    .encode()
    .unwrap();
    let unkeyed = change(
        Subject::Change(a),
        OpKind::UnsetField,
        11,
        trail_payload::encode_unset_field(&trail_schema::fields::LEGACY_KEYS).unwrap(),
    );
    append_records(
        || repo.open(),
        &[
            resolved,
            body(9, String::new()),
            related(OpKind::RemoveRelation, 10),
            unkeyed,
        ],
    );
    let resolved = store.tip().unwrap();

    pin(repo, store, base);
    append_records(|| repo.open(), &[create_b, legacy_b]);
    let parent_alone = store.tip().unwrap();
    (
        [
            base,
            child_alone,
            duplicate_key,
            open_conflict,
            resolved,
            parent_alone,
        ],
        [a, b, c],
    )
}

fn pin(repo: &GixFixture, store: &Store, tip: ObjectId) {
    let old = store.tip().unwrap();
    if old != tip {
        let backend = repo.open();
        let guard = backend.lock(|_| {}).unwrap();
        assert_eq!(
            backend.compare_and_swap(&guard, Some(old), tip).unwrap(),
            Swap::Moved
        );
    }
}
