// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::unwrap_used)]

use trail_config::{Config, ConfigMismatch, Error, compare};

#[test]
fn same_store_or_empty_remote_authorizes_only_the_named_remote() {
    let remote = "origin".parse().unwrap();
    let local = Config::parse(GOOD).unwrap();
    for tracking in [Some(local), None] {
        assert_eq!(compare(&remote, local, tracking).unwrap().remote(), &remote);
    }
}

#[test]
fn different_store_ids_refuse_a_push() {
    let remote = "origin".parse().unwrap();
    let local = Config::parse(GOOD).unwrap();
    let other = Config {
        store: "10000000000000000000000000".parse().unwrap(),
    };
    let error = compare(&remote, local, Some(other)).unwrap_err();
    assert_eq!(error, ConfigMismatch);
    assert_eq!(
        error.to_string(),
        "The Git remote holds different Trail data"
    );
}

const GOOD: &[u8] = b"{\"format\":1,\"store\":\"00000000000000000000000000\"}\n";

#[test]
fn encodes_only_format_and_store_with_one_line_feed() {
    let config = Config {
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
        "{\"format\":1}\n".to_owned(),
        "{\"format\":1,\"store\":0}\n".to_owned(),
        "{\"format\":1,\"min_key_length\":4,\"store\":\"00000000000000000000000000\"}\n".to_owned(),
        "[1]\n".to_owned(),
        std::str::from_utf8(GOOD)
            .unwrap()
            .replace(&"0".repeat(26), &"0".repeat(25)),
    ] {
        assert!(Config::parse(invalid.as_bytes()).is_err(), "{invalid:?}");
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
fn an_encoded_config_round_trips() {
    let config = Config {
        store: trail_nonce::Nonce::generate().unwrap(),
    };
    assert_eq!(Config::parse(&config.encode()).unwrap(), config);
}

#[test]
fn parses_a_format_one_config() {
    let config = Config::parse(GOOD).unwrap();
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
            refusal("{\"format\":0,\"store\":\"00000000000000000000000000\"}\n"),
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
        (refusal("{\"format\":1}\n"), "Couldn't read the JSON"),
        (
            refusal(&good.replace(&"0".repeat(26), &"0".repeat(25))),
            "Key `store` in config.json isn't valid",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}
