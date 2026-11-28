use trail_keys::{BoardKeys, ProjectKey, TaskKeyEntry};

use crate::id;

#[test]
fn skips_prefixes_another_tasks_legacy_key_reserves() {
    let project = "APP".parse().unwrap();
    let first = TaskKeyEntry {
        legacy_key: Some("APP-abc"),
        ..task("abcdx1", &project)
    };
    let first_id = first.id;
    let tasks = [
        first,
        TaskKeyEntry {
            id: id("b"),
            project_key: None,
            legacy_key: Some("APP-abc"),
        },
        TaskKeyEntry {
            id: id("c"),
            project_key: None,
            legacy_key: Some("APP-abcd"),
        },
    ];
    assert_eq!(
        BoardKeys::new(&tasks[..1], 3)
            .display_key(first_id)
            .as_deref(),
        Some("APP-abc")
    );
    assert_eq!(
        BoardKeys::new(&tasks, 3).display_key(first_id).as_deref(),
        Some("APP-abcdx")
    );
}

#[test]
fn shows_the_full_id_when_the_project_is_missing() {
    let tasks = [TaskKeyEntry {
        id: id("abcdx1"),
        project_key: None,
        legacy_key: None,
    }];
    let task = tasks[0].id;

    assert_eq!(
        BoardKeys::new(&tasks, 3).display_key(task),
        Some(task.to_string())
    );
}

fn task<'a>(prefix: &str, project: &'a ProjectKey) -> TaskKeyEntry<'a> {
    TaskKeyEntry {
        id: id(prefix),
        project_key: Some(project),
        legacy_key: None,
    }
}

#[test]
fn shows_the_shortest_unique_prefix_among_tasks_with_the_same_project_key() {
    let first_project: ProjectKey = "APP".parse().unwrap();
    let other_project_with_same_key = "APP".parse().unwrap();
    let unrelated_project = "BUG".parse().unwrap();
    let tasks = [
        task("abcdx1", &first_project),
        task("abcdx2", &other_project_with_same_key),
        task("abcdx13", &unrelated_project),
    ];
    let first = tasks[0].id;

    assert_eq!(
        BoardKeys::new(&tasks[..1], 3).display_key(first).as_deref(),
        Some("APP-abc")
    );
    let keys = BoardKeys::new(&tasks, 3);
    assert_eq!(keys.display_key(first).as_deref(), Some("APP-abcdx1"));
    assert_eq!(keys.display_key(tasks[1].id).as_deref(), Some("APP-abcdx2"));
    assert_eq!(keys.display_key(tasks[2].id).as_deref(), Some("BUG-abc"));
}
