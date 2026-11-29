use trail_keys::{BoardKeys, ResolveError, TaskKeyEntry};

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
            legacy_key: None,
        },
        TaskKeyEntry {
            id: second,
            project_key: Some(&project),
            legacy_key: None,
        },
        TaskKeyEntry {
            id: legacy_owner,
            project_key: Some(&project),
            legacy_key: Some("TRAIL-1"),
        },
    ];
    let keys = BoardKeys::new(&tasks, 1.try_into().unwrap());

    assert_eq!(
        keys.resolve_task(&"TRAIL-1".parse().unwrap()),
        Ok(legacy_owner)
    );
    assert_eq!(keys.resolve_mention("TRAIL-1"), Ok(legacy_owner));
}

#[test]
fn a_task_matching_via_prefix_and_legacy_key_is_only_one_candidate() {
    let app = "APP".parse().unwrap();
    let tasks = [
        TaskKeyEntry {
            id: id("a"),
            project_key: Some(&app),
            legacy_key: Some("APP-a"),
        },
        TaskKeyEntry {
            id: id("b"),
            project_key: None,
            legacy_key: Some("APP-a"),
        },
    ];

    let reference = "APP-a";
    assert_eq!(
        BoardKeys::new(&tasks[..1], 4.try_into().unwrap())
            .resolve_task(&reference.parse().unwrap()),
        Ok(tasks[0].id)
    );
    assert_eq!(
        BoardKeys::new(&tasks, 4.try_into().unwrap()).resolve_task(&reference.parse().unwrap()),
        Err(ResolveError::Ambiguous {
            reference: reference.into(),
            candidates: vec![tasks[0].id, tasks[1].id],
        })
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
            legacy_key: None,
        },
        TaskKeyEntry {
            id: last,
            project_key: Some(&app),
            legacy_key: Some(&first_key),
        },
    ];
    let keys = BoardKeys::new(&tasks, 4.try_into().unwrap());

    assert_eq!(keys.display_keys()[&first], first_key);
    assert_eq!(keys.resolve_task(&first_key.parse().unwrap()), Ok(first));
    assert_eq!(keys.resolve_mention(&first_key), Ok(first));
}

#[test]
fn legacy_fields_outside_the_qualified_key_grammar_do_not_resolve_as_mentions() {
    let invalid = [
        "A-1", "1A-1", "app-1", "APP-", "APP-İ", "APP-i", "APP-u", "APP-12-3",
    ];
    for key in invalid {
        let tasks = [TaskKeyEntry {
            id: id("a"),
            project_key: None,
            legacy_key: Some(key),
        }];
        assert_eq!(
            BoardKeys::new(&tasks, 4.try_into().unwrap()).resolve_mention(key),
            Err(ResolveError::NotFound(key.into()))
        );
    }
}

#[test]
fn legacy_keys_follow_the_task_after_a_project_change_and_ignore_the_minimum() {
    let app = "APP".parse().unwrap();
    let tasks = [TaskKeyEntry {
        id: id("ab12"),
        project_key: Some(&app),
        legacy_key: Some("OLD-1"),
    }];
    let keys = BoardKeys::new(&tasks, 4.try_into().unwrap());

    assert_eq!(
        keys.resolve_task(&"OLD-1".parse().unwrap()),
        Ok(tasks[0].id)
    );
    assert_eq!(keys.resolve_mention("OLD-1"), Ok(tasks[0].id));
    assert_eq!(
        keys.resolve_task(&"OLD-10".parse().unwrap()),
        Err(ResolveError::NotFound("OLD-10".into()))
    );
}

#[test]
fn mentions_only_resolve_qualified_prefixes_at_the_configured_minimum() {
    let app = "APP".parse().unwrap();
    let tasks = [TaskKeyEntry {
        id: id("ab12"),
        project_key: Some(&app),
        legacy_key: None,
    }];
    let keys = BoardKeys::new(&tasks, 4.try_into().unwrap());

    assert_eq!(
        keys.resolve_mention("APP-ab1"),
        Err(ResolveError::NotFound("APP-ab1".into()))
    );
    assert_eq!(
        keys.resolve_mention("ab12"),
        Err(ResolveError::NotFound("ab12".into()))
    );
    assert_eq!(keys.resolve_mention("APP-ab12"), Ok(tasks[0].id));
}

#[test]
fn command_resolves_display_keys_and_shorter_unique_qualified_prefixes() {
    let app = "APP".parse().unwrap();
    let bug = "BUG".parse().unwrap();
    let tasks = [
        TaskKeyEntry {
            id: id("ab1"),
            project_key: Some(&app),
            legacy_key: None,
        },
        TaskKeyEntry {
            id: id("ab2"),
            project_key: Some(&bug),
            legacy_key: None,
        },
    ];
    let keys = BoardKeys::new(&tasks, 4.try_into().unwrap());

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
    let tasks = [
        TaskKeyEntry {
            id: id("a1"),
            project_key: None,
            legacy_key: None,
        },
        TaskKeyEntry {
            id: id("a0"),
            project_key: None,
            legacy_key: None,
        },
        TaskKeyEntry {
            id: id("b"),
            project_key: None,
            legacy_key: None,
        },
    ];
    let keys = BoardKeys::new(&tasks, 4.try_into().unwrap());

    let error = keys.resolve_task(&"a".parse().unwrap()).unwrap_err();
    assert_eq!(
        error,
        ResolveError::Ambiguous {
            reference: "a".into(),
            candidates: vec![tasks[1].id, tasks[0].id]
        }
    );
    assert_eq!(
        error.to_string(),
        format!(
            "More than one task matches \"a\". Use more characters of the ID. The matches are: {}, {}.",
            tasks[1].id, tasks[0].id
        )
    );
}

#[test]
fn command_resolves_a_unique_bare_prefix_or_full_id() {
    let tasks = [
        TaskKeyEntry {
            id: id("a"),
            project_key: None,
            legacy_key: None,
        },
        TaskKeyEntry {
            id: id("b"),
            project_key: None,
            legacy_key: None,
        },
    ];
    let keys = BoardKeys::new(&tasks, 4.try_into().unwrap());

    assert_eq!(keys.resolve_task(&"a".parse().unwrap()), Ok(tasks[0].id));
    assert_eq!(
        keys.resolve_task(&tasks[1].id.to_string().parse().unwrap()),
        Ok(tasks[1].id)
    );
}
