// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::unwrap_used)]

mod display;
mod messages;
mod properties;
mod resolve;

use trail_id::EntityId;
use trail_keys::{
    MIN_KEY_LENGTH, ProjectKey, ResolveError, TaskQuery, TaskRef, key_with, resolve_with,
};
use trail_testkit::KeyRow;

fn key_for(row: KeyRow<'_>, rows: &[KeyRow<'_>]) -> String {
    let project = row.project_key.map(|key| key.parse().unwrap());
    let encoded = row.id.to_string();
    let neighbors = rows
        .iter()
        .filter(|other| {
            other.project_key == row.project_key
                && other.id.to_string().starts_with(&encoded[..MIN_KEY_LENGTH])
        })
        .map(|other| other.id);
    key_with(row.id, project.as_ref(), neighbors, |key| {
        Ok::<_, ResolveError>(
            rows.iter().all(|other| {
                other.id == row.id || !other.legacy_keys.iter().any(|claim| claim == key)
            }),
        )
    })
    .unwrap()
}

fn resolve_task(rows: &[KeyRow<'_>], reference: &TaskRef) -> Result<EntityId, ResolveError> {
    resolve_with(reference, |query| {
        Ok(rows
            .iter()
            .filter(|row| {
                let in_project =
                    |project: Option<&str>| project.is_none_or(|key| row.project_key == Some(key));
                match query {
                    TaskQuery::Exact { id, project } => row.id == id && in_project(project),
                    TaskQuery::Legacy(key) => row.legacy_keys.iter().any(|claim| claim == key),
                    TaskQuery::Prefix { text, project } => {
                        in_project(project) && row.id.to_string().starts_with(text)
                    }
                }
            })
            .map(|row| (row.id, row.id))
            .collect())
    })
}

#[test]
fn parses_command_references_before_the_store_is_read() {
    for value in ["APP-ab", "APP-12", "ab", &id("a").to_string()] {
        assert_eq!(value.parse::<TaskRef>().unwrap().as_str(), value);
    }
    for value in ["", "APP-", "A-12", "APP-o", "APP-a-b", "A"] {
        assert!(value.parse::<TaskRef>().is_err());
    }
}

fn id(prefix: &str) -> EntityId {
    format!("{prefix:0<52}").parse().unwrap()
}

#[test]
fn parses_only_project_keys_of_the_specified_shape() {
    for valid in ["AA", "B2", "A123456789012345"] {
        let key: ProjectKey = valid.parse().unwrap();
        assert_eq!(key.as_str(), valid);
        assert_eq!(key.to_string(), valid);
    }

    for invalid in ["", "A", "1A", "aB", "A-", "Aü", "A1234567890123456"] {
        assert!(invalid.parse::<ProjectKey>().is_err(), "{invalid:?}");
    }
}
