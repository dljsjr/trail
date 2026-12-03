use std::time::{Duration, Instant};

use trail_id::{EntityId, OpId};
use trail_keys::{DisplayKeys, ProjectKey, TaskKeyEntry};

use crate::id;

#[test]
fn keys_ten_thousand_tasks_quickly() {
    let project = "APP".parse().unwrap();
    let tasks: Vec<_> = (0..10_000_u32)
        .map(|n| TaskKeyEntry {
            id: EntityId::from(OpId::of(&n.to_le_bytes())),
            project_key: Some(&project),
            legacy_key: None,
        })
        .collect();
    let display = DisplayKeys::new(&tasks, 4.try_into().unwrap());

    let start = Instant::now();
    let keys = display.display_keys();
    let elapsed = start.elapsed();

    assert_eq!(keys.len(), tasks.len());
    // A walk over every id for each task took 77 s; sorting takes about 50 ms.
    // The bound only has to tell the two apart on a machine busy with
    // parallel builds, where a tight bound failed the gate.
    assert!(elapsed < Duration::from_secs(10), "keying took {elapsed:?}");
}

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
        DisplayKeys::new(&tasks[..1], 3.try_into().unwrap()).display_keys()[&first_id],
        "APP-abc"
    );
    assert_eq!(
        DisplayKeys::new(&tasks, 3.try_into().unwrap()).display_keys()[&first_id],
        "APP-abcdx"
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
        DisplayKeys::new(&tasks, 3.try_into().unwrap()).display_keys()[&task],
        task.to_string()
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
        task("q", &first_project),
        task("abcdx2", &other_project_with_same_key),
        task("abcdx13", &unrelated_project),
    ];
    let first = tasks[0].id;

    assert_eq!(
        DisplayKeys::new(&tasks[..1], 3.try_into().unwrap()).display_keys()[&first],
        "APP-abc"
    );
    let keys = DisplayKeys::new(&tasks, 3.try_into().unwrap()).display_keys();
    assert_eq!(keys[&first], "APP-abcdx1");
    assert_eq!(keys[&tasks[1].id], "APP-q00");
    assert_eq!(keys[&tasks[2].id], "APP-abcdx2");
    assert_eq!(keys[&tasks[3].id], "BUG-abc");
}
