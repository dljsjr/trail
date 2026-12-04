use std::collections::BTreeSet;

use proptest::prelude::*;
use trail_keys::{DisplayKeys, ProjectKey, TaskKeyEntry};

use crate::id;

type TaskSpec = (String, usize, Vec<(usize, usize, usize)>);

fn tasks_and_minimum() -> impl Strategy<Value = (Vec<TaskSpec>, u8)> {
    (
        prop::collection::vec(
            (
                "[01ab]{0,6}",
                0usize..3,
                prop::collection::vec((0usize..3, 0usize..12, 1usize..13), 0..3),
            ),
            1..12,
        ),
        1u8..6,
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn every_display_key_is_unique_and_resolves_to_its_task((specs, min_key_length) in tasks_and_minimum()) {
        let projects: [ProjectKey; 2] = ["AA".parse().unwrap(), "BB".parse().unwrap()];
        let mut seen_ids = BTreeSet::new();
        let specs: Vec<_> = specs
            .into_iter()
            .filter_map(|(prefix, project, legacy)| {
                let id = id(&prefix);
                seen_ids.insert(id).then_some((id, project, legacy))
            })
            .collect();
        let legacy: Vec<Vec<_>> = specs.iter().map(|(_, _, aliases)| {
            aliases.iter().map(|&(project, target, length)| {
                let target = specs[target % specs.len()].0.to_string();
                format!("{}-{}", ["AA", "BB", "CC"][project], &target[..length])
            }).collect::<BTreeSet<_>>().into_iter().collect()
        }).collect();
        let tasks: Vec<_> = specs.iter().zip(&legacy)
            .map(|((id, project, _), legacy_keys)| TaskKeyEntry {
                id: *id,
                project_key: projects.get(*project),
                legacy_keys,
            })
            .collect();
        let display = DisplayKeys::new(&tasks, min_key_length.try_into().unwrap());

        let keys = display.display_keys();

        prop_assert_eq!(keys.len(), tasks.len());
        let mut seen_keys = BTreeSet::new();
        for (task, key) in &keys {
            prop_assert!(seen_keys.insert(key.as_str()), "two tasks show {}", key);
            prop_assert_eq!(display.resolve_task(&key.parse().unwrap()), Ok(*task), "command input {}", key);
            // Bare ids appear in command input but not in mentions (spec 6.3).
            if key.contains('-') {
                prop_assert_eq!(display.resolve_mention(key), Ok(*task), "mention {}", key);
            }
        }
    }
}
