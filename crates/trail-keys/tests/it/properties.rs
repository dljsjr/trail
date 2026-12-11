use std::collections::BTreeSet;

use hegel::{PrintableGenerator, TestCase, generators as gs};
use trail_testkit::{KeyRow, whole_board_key};

use crate::{id, key_for, resolve_task};

type TaskSpec = (String, usize, Vec<(usize, usize, usize)>);

fn tasks() -> impl PrintableGenerator<Vec<TaskSpec>> {
    let legacy_key = hegel::tuples!(
        gs::integers::<usize>().max_value(2),
        gs::integers::<usize>().max_value(11),
        gs::integers::<usize>().min_value(1).max_value(12),
    );
    gs::vecs(hegel::tuples!(
        gs::text().alphabet("01ab").max_size(6),
        gs::integers::<usize>().max_value(2),
        gs::vecs(legacy_key).max_size(2),
    ))
    .min_size(1)
    .max_size(11)
}

#[hegel::test(test_cases = 2000)]
fn every_display_key_is_unique_and_resolves_to_its_task(tc: TestCase) {
    let specs = tc.draw(tasks());
    let projects = [Some("AA"), Some("BB"), None];
    let mut seen_ids = BTreeSet::new();
    let specs: Vec<_> = specs
        .into_iter()
        .filter_map(|(prefix, project, legacy)| {
            let id = id(&prefix);
            seen_ids.insert(id).then_some((id, project, legacy))
        })
        .collect();
    let legacy: Vec<Vec<_>> = specs
        .iter()
        .map(|(_, _, aliases)| {
            aliases
                .iter()
                .map(|&(project, target, length)| {
                    let target = specs[target % specs.len()].0.to_string();
                    format!("{}-{}", ["AA", "BB", "CC"][project], &target[..length])
                })
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect()
        })
        .collect();
    let tasks: Vec<_> = specs
        .iter()
        .zip(&legacy)
        .map(|((id, project, _), legacy_keys)| KeyRow {
            id: *id,
            project_key: projects[*project],
            legacy_keys,
        })
        .collect();
    let mut seen_keys = BTreeSet::new();
    for &task in &tasks {
        let key = key_for(task, &tasks);
        assert_eq!(key, whole_board_key(task, &tasks));
        assert_eq!(
            resolve_task(&tasks, &key.parse().unwrap()),
            Ok(task.id),
            "command input {key}",
        );
        assert!(seen_keys.insert(key.clone()), "two tasks show {key}");
    }
}
