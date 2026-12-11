// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::unwrap_used)]

mod display;
mod messages;
mod properties;
mod queries;
mod resolve;

use trail_id::EntityId;
use trail_keys::{ProjectKey, TaskRef};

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
