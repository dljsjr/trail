mod display;
mod properties;
mod resolve;

use trail_id::EntityId;
use trail_keys::ProjectKey;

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
