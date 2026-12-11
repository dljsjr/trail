use trail_keys::ResolveError;
use trail_testkit::KeyRow;

use crate::{id, key_for, resolve_task};

#[test]
fn a_unique_legacy_key_wins_over_id_prefixes() {
    let first = id("10");
    let second = id("11");
    let legacy_owner = id("20");
    let tasks = [
        KeyRow {
            id: first,
            project_key: Some("TRAIL"),
            legacy_keys: &[],
        },
        KeyRow {
            id: second,
            project_key: Some("TRAIL"),
            legacy_keys: &[],
        },
        KeyRow {
            id: legacy_owner,
            project_key: Some("TRAIL"),
            legacy_keys: &["TRAIL-1".to_owned()],
        },
    ];

    assert_eq!(
        resolve_task(&tasks, &"TRAIL-1".parse().unwrap()),
        Ok(legacy_owner)
    );
}

#[test]
fn multiple_legacy_owners_and_prefixes_give_one_sorted_list_of_candidates() {
    let reference = "APP-abcd";
    let parsed = reference.parse().unwrap();
    let legacy = &[reference.to_owned()];
    let sole_legacy = KeyRow {
        id: id("abcd2"),
        project_key: Some("APP"),
        legacy_keys: legacy,
    };
    let prefix = KeyRow {
        id: id("abcd1"),
        project_key: Some("APP"),
        legacy_keys: &[],
    };
    let second_legacy = KeyRow {
        id: id("beef"),
        project_key: Some("OTHER"),
        legacy_keys: legacy,
    };

    let tasks = [sole_legacy, prefix];
    assert_eq!(resolve_task(&tasks, &parsed), Ok(sole_legacy.id));

    let tasks = [second_legacy, sole_legacy, prefix];
    let error = resolve_task(&tasks, &parsed).unwrap_err();
    assert_eq!(error.to_string(), "More than one task matches `APP-abcd`");
    assert_eq!(
        error,
        ResolveError::Ambiguous {
            reference: reference.into(),
            candidates: vec![prefix.id, sole_legacy.id, second_legacy.id],
        }
    );
}

#[test]
fn full_qualified_id_wins_when_shorter_prefixes_are_exhausted() {
    let first = id("a");
    let first_key = format!("APP-{first}");
    let last = id(&format!("{}g", &first.to_string()[..51]));
    let tasks = [
        KeyRow {
            id: first,
            project_key: Some("APP"),
            legacy_keys: &[],
        },
        KeyRow {
            id: last,
            project_key: Some("APP"),
            legacy_keys: std::slice::from_ref(&first_key),
        },
    ];

    assert_eq!(key_for(tasks[0], &tasks), first_key);
    assert_eq!(resolve_task(&tasks, &first_key.parse().unwrap()), Ok(first));
}

#[test]
fn a_legacy_owner_in_another_project_reserves_a_display_spelling() {
    let tasks = [
        KeyRow {
            id: id("abcd1"),
            project_key: Some("APP"),
            legacy_keys: &[],
        },
        KeyRow {
            id: id("b"),
            project_key: Some("OTHER"),
            legacy_keys: &["APP-abcd".to_owned()],
        },
    ];

    assert_eq!(
        resolve_task(&tasks, &"APP-abcd".parse().unwrap()),
        Ok(tasks[1].id)
    );
    assert_eq!(key_for(tasks[0], &tasks), "APP-abcd1");
    assert_eq!(
        resolve_task(&tasks, &"APP-abcd1".parse().unwrap()),
        Ok(tasks[0].id)
    );
}

#[test]
fn legacy_keys_follow_the_task_after_a_project_change() {
    let tasks = [KeyRow {
        id: id("ab12"),
        project_key: Some("APP"),
        legacy_keys: &["OLD-1".to_owned()],
    }];

    assert_eq!(
        resolve_task(&tasks, &"OLD-1".parse().unwrap()),
        Ok(tasks[0].id)
    );
    assert_eq!(
        resolve_task(&tasks, &"OLD-10".parse().unwrap()),
        Err(ResolveError::NotFound("OLD-10".into()))
    );
}

#[test]
fn command_resolves_display_keys_and_shorter_unique_qualified_prefixes() {
    let tasks = [
        KeyRow {
            id: id("ab1"),
            project_key: Some("APP"),
            legacy_keys: &[],
        },
        KeyRow {
            id: id("ab2"),
            project_key: Some("BUG"),
            legacy_keys: &[],
        },
    ];

    assert_eq!(
        resolve_task(&tasks, &key_for(tasks[0], &tasks).parse().unwrap()),
        Ok(tasks[0].id)
    );
    assert_eq!(
        resolve_task(&tasks, &"APP-a".parse().unwrap()),
        Ok(tasks[0].id)
    );
    assert_eq!(
        resolve_task(&tasks, &"APP-ab2".parse().unwrap()),
        Err(ResolveError::NotFound("APP-ab2".into()))
    );
}

#[test]
fn ambiguous_prefix_lists_every_candidate() {
    let tasks = [
        KeyRow {
            id: id("a1"),
            project_key: Some("APP"),
            legacy_keys: &[],
        },
        KeyRow {
            id: id("a0"),
            project_key: Some("APP"),
            legacy_keys: &[],
        },
        KeyRow {
            id: id("b"),
            project_key: Some("APP"),
            legacy_keys: &[],
        },
    ];

    let error = resolve_task(&tasks, &"a".parse().unwrap()).unwrap_err();
    assert_eq!(
        error,
        ResolveError::Ambiguous {
            reference: "a".into(),
            candidates: vec![tasks[1].id, tasks[0].id]
        }
    );
}

#[test]
fn command_resolves_a_unique_bare_prefix_or_full_id() {
    let tasks = [
        KeyRow {
            id: id("a"),
            project_key: Some("APP"),
            legacy_keys: &[],
        },
        KeyRow {
            id: id("b"),
            project_key: Some("APP"),
            legacy_keys: &[],
        },
    ];

    assert_eq!(resolve_task(&tasks, &"a".parse().unwrap()), Ok(tasks[0].id));
    assert_eq!(
        resolve_task(&tasks, &tasks[1].id.to_string().parse().unwrap()),
        Ok(tasks[1].id)
    );
}
