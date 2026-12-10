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
            legacy_keys: &[],
        })
        .collect();
    let display = DisplayKeys::new(&tasks);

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
fn skips_every_prefix_another_tasks_legacy_keys_reserve() {
    let project = "APP".parse().unwrap();
    let first = TaskKeyEntry {
        legacy_keys: &["APP-abcd".to_owned()],
        ..task("abcdx1", &project)
    };
    let first_id = first.id;
    let tasks = [
        first,
        TaskKeyEntry {
            id: id("b"),
            project_key: Some(&project),
            legacy_keys: &["APP-abcd".to_owned(), "APP-abcdx".to_owned()],
        },
    ];
    assert_eq!(
        DisplayKeys::new(&tasks[..1]).display_keys()[&first_id],
        "APP-abcd"
    );
    assert_eq!(
        DisplayKeys::new(&tasks).display_keys()[&first_id],
        "APP-abcdx1"
    );
}

#[test]
fn batch_and_one_row_keys_agree_when_a_neighbor_prefix_is_reserved() {
    let app = "APP".parse().unwrap();
    let other = "OTHER".parse().unwrap();
    let first = task("abcdx1", &app);
    let second = task("abcdx2", &app);
    let reserved = TaskKeyEntry {
        legacy_keys: &["APP-abcdx1".to_owned()],
        ..task("b", &other)
    };
    let tasks = [reserved, second, first];
    let display = DisplayKeys::new(&tasks);
    let mut visited = Vec::new();
    display.for_each_key(|row, key| {
        assert_eq!(key, display.key_for(row));
        visited.push((row.id, key));
    });

    assert_eq!(
        visited,
        [
            (first.id, "APP-abcdx10".to_owned()),
            (second.id, "APP-abcdx2".to_owned()),
            (reserved.id, "OTHER-b000".to_owned()),
        ]
    );
    assert_eq!(
        display.keys_matching(|id| id == first.id),
        [(first.id, "APP-abcdx10".to_owned())].into()
    );
}

fn task<'a>(prefix: &str, project: &'a ProjectKey) -> TaskKeyEntry<'a> {
    TaskKeyEntry {
        id: id(prefix),
        project_key: Some(project),
        legacy_keys: &[],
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
        DisplayKeys::new(&tasks[..1]).display_keys()[&first],
        "APP-abcd"
    );
    let keys = DisplayKeys::new(&tasks).display_keys();
    assert_eq!(keys[&first], "APP-abcdx1");
    assert_eq!(keys[&tasks[1].id], "APP-q000");
    assert_eq!(keys[&tasks[2].id], "APP-abcdx2");
    assert_eq!(keys[&tasks[3].id], "BUG-abcd");
}
