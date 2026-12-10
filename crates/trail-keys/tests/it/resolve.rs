use trail_keys::{DisplayKeys, ResolveError, TaskKeyEntry};

use crate::id;

#[test]
fn a_unique_legacy_key_wins_over_id_prefixes() {
    let project = "TRAIL".parse().unwrap();
    let first = id("10");
    let second = id("11");
    let legacy_owner = id("20");
    let tasks = [
        TaskKeyEntry {
            id: first,
            project_key: Some(&project),
            legacy_keys: &[],
        },
        TaskKeyEntry {
            id: second,
            project_key: Some(&project),
            legacy_keys: &[],
        },
        TaskKeyEntry {
            id: legacy_owner,
            project_key: Some(&project),
            legacy_keys: &["TRAIL-1".to_owned()],
        },
    ];
    let keys = DisplayKeys::new(&tasks);

    assert_eq!(
        keys.resolve_task(&"TRAIL-1".parse().unwrap()),
        Ok(legacy_owner)
    );
}

#[test]
fn multiple_legacy_owners_and_prefixes_give_one_sorted_list_of_candidates() {
    let app = "APP".parse().unwrap();
    let other = "OTHER".parse().unwrap();
    let reference = "APP-abcd";
    let parsed = reference.parse().unwrap();
    let legacy = &[reference.to_owned()];
    let sole_legacy = TaskKeyEntry {
        id: id("abcd2"),
        project_key: Some(&app),
        legacy_keys: legacy,
    };
    let prefix = TaskKeyEntry {
        id: id("abcd1"),
        project_key: Some(&app),
        legacy_keys: &[],
    };
    let second_legacy = TaskKeyEntry {
        id: id("beef"),
        project_key: Some(&other),
        legacy_keys: legacy,
    };

    let tasks = [sole_legacy, prefix];
    assert_eq!(
        DisplayKeys::new(&tasks).resolve_task(&parsed),
        Ok(sole_legacy.id)
    );

    let tasks = [second_legacy, sole_legacy, prefix];
    let error = DisplayKeys::new(&tasks).resolve_task(&parsed).unwrap_err();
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
    let app = "APP".parse().unwrap();
    let first = id("a");
    let first_key = format!("APP-{first}");
    let last = id(&format!("{}g", &first.to_string()[..51]));
    let tasks = [
        TaskKeyEntry {
            id: first,
            project_key: Some(&app),
            legacy_keys: &[],
        },
        TaskKeyEntry {
            id: last,
            project_key: Some(&app),
            legacy_keys: std::slice::from_ref(&first_key),
        },
    ];
    let keys = DisplayKeys::new(&tasks);

    assert_eq!(keys.display_keys()[&first], first_key);
    assert_eq!(keys.resolve_task(&first_key.parse().unwrap()), Ok(first));
}

#[test]
fn a_legacy_owner_in_another_project_reserves_a_display_spelling() {
    let app = "APP".parse().unwrap();
    let elsewhere = "OTHER".parse().unwrap();
    let tasks = [
        TaskKeyEntry {
            id: id("abcd1"),
            project_key: Some(&app),
            legacy_keys: &[],
        },
        TaskKeyEntry {
            id: id("b"),
            project_key: Some(&elsewhere),
            legacy_keys: &["APP-abcd".to_owned()],
        },
    ];
    let keys = DisplayKeys::new(&tasks);

    assert_eq!(
        keys.resolve_task(&"APP-abcd".parse().unwrap()),
        Ok(tasks[1].id)
    );
    assert_eq!(keys.display_keys()[&tasks[0].id], "APP-abcd1");
    assert_eq!(
        keys.resolve_task(&"APP-abcd1".parse().unwrap()),
        Ok(tasks[0].id)
    );
}

#[test]
fn legacy_keys_follow_the_task_after_a_project_change() {
    let app = "APP".parse().unwrap();
    let tasks = [TaskKeyEntry {
        id: id("ab12"),
        project_key: Some(&app),
        legacy_keys: &["OLD-1".to_owned()],
    }];
    let keys = DisplayKeys::new(&tasks);

    assert_eq!(
        keys.resolve_task(&"OLD-1".parse().unwrap()),
        Ok(tasks[0].id)
    );
    assert_eq!(
        keys.resolve_task(&"OLD-10".parse().unwrap()),
        Err(ResolveError::NotFound("OLD-10".into()))
    );
}

#[test]
fn command_resolves_display_keys_and_shorter_unique_qualified_prefixes() {
    let app = "APP".parse().unwrap();
    let bug = "BUG".parse().unwrap();
    let tasks = [
        TaskKeyEntry {
            id: id("ab1"),
            project_key: Some(&app),
            legacy_keys: &[],
        },
        TaskKeyEntry {
            id: id("ab2"),
            project_key: Some(&bug),
            legacy_keys: &[],
        },
    ];
    let keys = DisplayKeys::new(&tasks);

    let displays = keys.display_keys();
    assert_eq!(
        keys.resolve_task(&displays[&tasks[0].id].parse().unwrap()),
        Ok(tasks[0].id)
    );
    assert_eq!(
        keys.resolve_task(&"APP-a".parse().unwrap()),
        Ok(tasks[0].id)
    );
    assert_eq!(
        keys.resolve_task(&"APP-ab2".parse().unwrap()),
        Err(ResolveError::NotFound("APP-ab2".into()))
    );
}

#[test]
fn ambiguous_prefix_lists_every_candidate() {
    let app = "APP".parse().unwrap();
    let tasks = [
        TaskKeyEntry {
            id: id("a1"),
            project_key: Some(&app),
            legacy_keys: &[],
        },
        TaskKeyEntry {
            id: id("a0"),
            project_key: Some(&app),
            legacy_keys: &[],
        },
        TaskKeyEntry {
            id: id("b"),
            project_key: Some(&app),
            legacy_keys: &[],
        },
    ];
    let keys = DisplayKeys::new(&tasks);

    let error = keys.resolve_task(&"a".parse().unwrap()).unwrap_err();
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
    let app = "APP".parse().unwrap();
    let tasks = [
        TaskKeyEntry {
            id: id("a"),
            project_key: Some(&app),
            legacy_keys: &[],
        },
        TaskKeyEntry {
            id: id("b"),
            project_key: Some(&app),
            legacy_keys: &[],
        },
    ];
    let keys = DisplayKeys::new(&tasks);

    assert_eq!(keys.resolve_task(&"a".parse().unwrap()), Ok(tasks[0].id));
    assert_eq!(
        keys.resolve_task(&tasks[1].id.to_string().parse().unwrap()),
        Ok(tasks[1].id)
    );
}
