use trail_config::{Config, ConfigMatch, ConfigMismatch, Error, MinKeyLength};
use trail_object_id::ObjectId;

fn compare(
    local: Option<ObjectId>,
    tracking: Option<ObjectId>,
    has_non_config_refs: bool,
) -> Result<ConfigMatch, ConfigMismatch> {
    trail_config::compare(
        &"origin".parse().unwrap(),
        local,
        tracking,
        has_non_config_refs,
    )
}

#[test]
fn the_same_config_tip_means_the_same_store() {
    let ConfigMatch::Same(permit) =
        compare(Some([2; 20].into()), Some([2; 20].into()), true).unwrap()
    else {
        panic!("the same config should permit a push");
    };
    assert_eq!(permit.remote().as_str(), "origin");
}

#[test]
fn different_config_tips_mean_different_stores() {
    let error = compare(Some([2; 20].into()), Some([3; 20].into()), false).unwrap_err();
    assert_eq!(error, ConfigMismatch::ForeignStore);
    assert_eq!(
        error.to_string(),
        "The Git remote holds different Trail data"
    );
}

#[test]
fn joining_returns_the_tracking_config_tip_when_local_config_is_absent() {
    assert_eq!(
        compare(None, Some([3; 20].into()), true),
        Ok(ConfigMatch::Join([3; 20].into()))
    );
}

#[test]
fn a_remote_with_other_trail_refs_but_no_config_is_refused() {
    for local in [None, Some([2; 20].into())] {
        let error = compare(local, None, true).unwrap_err();
        assert_eq!(error, ConfigMismatch::MissingRemoteConfig);
        assert_eq!(
            error.to_string(),
            "The Git remote holds Trail data without Git ref `refs/trail/config`"
        );
    }
}

#[test]
fn a_remote_without_any_trail_refs_is_empty() {
    let ConfigMatch::Empty(permit) = compare(Some([2; 20].into()), None, false).unwrap() else {
        panic!("an empty remote should permit a push");
    };
    assert_eq!(permit.remote().as_str(), "origin");
}

#[test]
fn neither_side_having_trail_refs_is_not_a_store_to_share() {
    assert_eq!(compare(None, None, false), Ok(ConfigMatch::NoStore));
}

const GOOD: &[u8] =
    b"{\"format\":1,\"min_key_length\":4,\"store\":\"00000000000000000000000000\"}\n";

#[test]
fn encodes_canonical_bytes_with_one_line_feed_and_the_default_key_length() {
    let config = Config {
        min_key_length: MinKeyLength::default(),
        store: "00000000000000000000000000".parse().unwrap(),
    };
    assert_eq!(config.encode(), GOOD);
}

#[test]
fn refuses_malformed_configuration() {
    for invalid in [
        std::str::from_utf8(GOOD).unwrap().trim_end().to_owned(),
        format!(" {}", std::str::from_utf8(GOOD).unwrap()),
        format!("{}\n", std::str::from_utf8(GOOD).unwrap()),
        "{}\n".to_owned(),
        "{\"format\":1,\"min_key_length\":4}\n".to_owned(),
        "{\"format\":1,\"min_key_length\":4,\"store\":0}\n".to_owned(),
        "{\"format\":1,\"min_key_length\":\"4\",\"store\":\"00000000000000000000000000\"}\n"
            .to_owned(),
        "[1]\n".to_owned(),
        std::str::from_utf8(GOOD)
            .unwrap()
            .replace(&"0".repeat(26), &"0".repeat(25)),
    ] {
        assert!(Config::parse(invalid.as_bytes()).is_err(), "{invalid:?}");
    }
}

#[test]
fn accepts_only_key_lengths_between_one_and_twelve() {
    let good = std::str::from_utf8(GOOD).unwrap();
    for (value, valid) in [
        ("0", false),
        ("1", true),
        ("12", true),
        ("13", false),
        ("1.5", false),
    ] {
        let bytes = good.replace(":4,", &format!(":{value},"));
        assert_eq!(Config::parse(bytes.as_bytes()).is_ok(), valid, "{value}");
    }
}

#[test]
fn a_bad_config_member_names_its_position() {
    use std::error::Error as _;

    let bytes = std::str::from_utf8(GOOD)
        .unwrap()
        .replace('{', "{\"extra\":true,");
    let error = Config::parse(bytes.as_bytes()).unwrap_err();
    let cause = error.source().unwrap().to_string();
    assert!(cause.contains("unknown field `extra`"), "{cause}");
    assert!(cause.contains("line 1 column"), "{cause}");
}

#[test]
fn a_newer_format_is_refused_as_newer() {
    let bytes = std::str::from_utf8(GOOD).unwrap().replace(":1,", ":2,");
    assert!(matches!(
        Config::parse(bytes.as_bytes()),
        Err(Error::NewerFormat(2))
    ));
}

#[test]
fn a_format_that_no_version_can_have_is_refused_as_a_bad_member() {
    for format in ["0", "-1", "1.5", "\"1\""] {
        let bytes = std::str::from_utf8(GOOD)
            .unwrap()
            .replace(":1,", &format!(":{format},"));
        assert!(
            matches!(
                Config::parse(bytes.as_bytes()),
                Err(Error::Member("format"))
            ),
            "{format}"
        );
    }
}

#[test]
fn encoded_config_round_trips_at_every_key_length() {
    for length in 1..=12 {
        let config = Config {
            min_key_length: length.try_into().unwrap(),
            store: trail_nonce::Nonce::generate(),
        };
        assert_eq!(Config::parse(&config.encode()).unwrap(), config);
    }
}

#[test]
fn parses_a_format_one_config() {
    let config = Config::parse(GOOD).unwrap();
    assert_eq!(config.min_key_length.get(), 4);
    assert_eq!(config.store.to_string(), "00000000000000000000000000");
}

fn refusal(config: &str) -> Error {
    Config::parse(config.as_bytes()).unwrap_err()
}

#[test]
fn each_refusal_says_what_is_wrong_with_config_json() {
    let good = std::str::from_utf8(GOOD).unwrap();
    let cases = [
        (
            refusal(good.trim_end()),
            "config.json doesn't end with a newline",
        ),
        (
            refusal(&good.replace("{\"", "{ \"")),
            "The JSON isn't in the exact form Trail writes",
        ),
        (refusal("[1]\n"), "config.json isn't a JSON object"),
        (
            refusal("{\"format\":0,\"min_key_length\":4}\n"),
            "Key `format` in config.json is missing or not valid",
        ),
        (
            refusal(&good.replace("\"format\":1", "\"format\":2")),
            "config.json was written by a newer version of Trail (format 2)",
        ),
        (
            refusal(&good.replace("}\n", ",\"z\":1}\n")),
            "Couldn't read the JSON",
        ),
        (
            refusal("{\"format\":1,\"min_key_length\":4}\n"),
            "Couldn't read the JSON",
        ),
        (
            refusal(&good.replace(&"0".repeat(26), &"0".repeat(25))),
            "Key `store` in config.json isn't valid",
        ),
        (
            refusal(&good.replace("\"min_key_length\":4", "\"min_key_length\":13")),
            "Key `min_key_length` in config.json isn't valid",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn a_key_length_out_of_range_says_the_range() {
    assert_eq!(
        MinKeyLength::try_from(13).unwrap_err().to_string(),
        "The minimum key length must be a whole number from 1 to 12"
    );
}
