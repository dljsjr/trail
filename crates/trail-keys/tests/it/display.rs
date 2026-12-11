use trail_testkit::KeyRow;

use crate::{id, key_for};

#[test]
fn skips_every_prefix_another_tasks_legacy_keys_reserve() {
    let first = KeyRow {
        legacy_keys: &["APP-abcd".to_owned()],
        ..task("abcdx1", "APP")
    };
    let owner = KeyRow {
        legacy_keys: &["APP-abcd".to_owned(), "APP-abcdx".to_owned()],
        ..task("b", "APP")
    };

    assert_eq!(key_for(first, &[first]), "APP-abcd");
    assert_eq!(key_for(first, &[first, owner]), "APP-abcdx1");
}

#[test]
fn a_neighbor_and_a_legacy_claim_can_both_lengthen_a_key() {
    let first = task("abcdx1", "APP");
    let second = task("abcdx2", "APP");
    let reserved = KeyRow {
        legacy_keys: &["APP-abcdx1".to_owned()],
        ..task("b", "OTHER")
    };

    assert_eq!(key_for(first, &[reserved, second, first]), "APP-abcdx10");
    assert_eq!(key_for(second, &[reserved, second, first]), "APP-abcdx2");
}

fn task<'a>(prefix: &str, project: &'a str) -> KeyRow<'a> {
    KeyRow {
        id: id(prefix),
        project_key: Some(project),
        legacy_keys: &[],
    }
}

#[test]
fn shows_the_shortest_unique_prefix_among_tasks_with_the_same_project_key() {
    let tasks = [
        task("abcdx1", "APP"),
        task("q", "APP"),
        task("abcdx2", "APP"),
        task("abcdx13", "BUG"),
    ];

    assert_eq!(key_for(tasks[0], &tasks[..1]), "APP-abcd");
    assert_eq!(
        tasks.map(|row| key_for(row, &tasks)),
        ["APP-abcdx1", "APP-q000", "APP-abcdx2", "BUG-abcd"]
    );
}
