use std::collections::BTreeMap;

use hegel::{TestCase, generators as gs};
use trail_id::EntityId;
use trail_keys::{
    DisplayKeys, MIN_KEY_LENGTH, ProjectKey, ResolveError, TaskKeyEntry, TaskQuery, TaskRef,
    key_with, resolve_with,
};

#[hegel::test(test_cases = 200)]
fn lookup_through_sorted_candidates_matches_the_whole_board(tc: TestCase) {
    let cases = tc.draw(
        gs::vecs(hegel::tuples!(
            gs::integers::<u8>().max_value(3),
            gs::integers::<usize>().max_value(3),
            gs::integers::<usize>().max_value(15),
            gs::integers::<usize>().min_value(1).max_value(52),
        ))
        .min_size(1)
        .max_size(16),
    );
    let projects: [Option<ProjectKey>; 4] = [
        Some("AA".parse().unwrap()),
        Some("AA".parse().unwrap()),
        Some("BB".parse().unwrap()),
        None,
    ];
    let ids: Vec<_> = cases
        .iter()
        .enumerate()
        .map(|(i, (group, _, _, _))| {
            let mut raw = [0; 32];
            raw[0] = *group;
            raw[3] = i as u8;
            EntityId::from_bytes(raw).to_string()
        })
        .collect();
    let aliases: Vec<_> = cases
        .iter()
        .map(|(_, p, target, _)| {
            let target = &ids[target % ids.len()];
            let project = if *p == 2 { "BB" } else { "AA" };
            vec![format!("{project}-{}", &target[..MIN_KEY_LENGTH])]
        })
        .collect();
    let rows: Vec<_> = cases
        .iter()
        .zip(&ids)
        .zip(&aliases)
        .map(|(((.., p, _, _), text), aliases)| TaskKeyEntry {
            id: text.parse().unwrap(),
            project_key: projects[*p].as_ref(),
            legacy_keys: aliases,
        })
        .collect();
    let mut sorted: Vec<_> = ids
        .iter()
        .map(String::as_str)
        .zip(rows.iter().copied())
        .collect();
    sorted.sort_unstable_by_key(|(key, _)| *key);
    let exact: BTreeMap<_, _> = rows.iter().map(|row| (row.id, *row)).collect();
    let mut legacy: BTreeMap<&str, Vec<_>> = BTreeMap::new();
    for row in &rows {
        for key in row.legacy_keys {
            legacy.entry(key).or_default().push(row.id);
        }
    }
    let display = DisplayKeys::new(&rows);
    let batch = display.display_keys();
    for ((row, (_, _, _, length)), text) in rows.iter().zip(&cases).zip(&ids) {
        let neighbors = prefix_range(&sorted, &text[..MIN_KEY_LENGTH])
            .filter(|other| other.project_key == row.project_key)
            .map(|other| other.id);
        let new_key = key_with(row.id, row.project_key, neighbors, |key| {
            Ok::<_, ResolveError>(
                legacy
                    .get(key)
                    .is_none_or(|owners| owners.iter().all(|owner| *owner == row.id)),
            )
        })
        .unwrap();
        assert_eq!(new_key, display.key_for(row));
        assert_eq!(batch.get(&row.id), Some(&new_key));
        let prefix = &text[..*length];
        let qualified = format!("AA-{prefix}");
        for reference in [
            text.as_str(),
            prefix,
            qualified.as_str(),
            new_key.as_str(),
            row.legacy_keys[0].as_str(),
        ] {
            let reference: TaskRef = reference.parse().unwrap();
            let resolved = resolve_with(&reference, |query| {
                let project_matches = |row: TaskKeyEntry<'_>, project: Option<&str>| {
                    project.is_none_or(|key| row.project_key.is_some_and(|p| p.as_str() == key))
                };
                let ids: Vec<_> = match query {
                    TaskQuery::Exact { id, project } => exact
                        .get(&id)
                        .filter(|row| project_matches(**row, project))
                        .map(|row| row.id)
                        .into_iter()
                        .collect(),
                    TaskQuery::Legacy(key) => legacy.get(key).cloned().unwrap_or_default(),
                    TaskQuery::Prefix { text, project } => prefix_range(&sorted, text)
                        .filter(|row| project_matches(*row, project))
                        .map(|row| row.id)
                        .collect(),
                };
                Ok::<_, ResolveError>(ids.into_iter().rev().map(|id| (id, id)).collect())
            });
            assert_eq!(resolved, display.resolve_task(&reference));
        }
    }
}

fn prefix_range<'a>(
    sorted: &'a [(&'a str, TaskKeyEntry<'a>)],
    prefix: &'a str,
) -> impl Iterator<Item = TaskKeyEntry<'a>> {
    let first = sorted.partition_point(|(text, _)| *text < prefix);
    sorted[first..]
        .iter()
        .take_while(move |(text, _)| text.starts_with(prefix))
        .map(|(_, row)| *row)
}
