use trail_config::{Config, Error, MinKeyLength};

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
fn refuses_extra_members() {
    let bytes = std::str::from_utf8(GOOD)
        .unwrap()
        .replace('{', "{\"extra\":true,");
    assert!(matches!(
        Config::parse(bytes.as_bytes()),
        Err(Error::ExtraMember)
    ));
}

#[test]
fn refuses_unsupported_formats() {
    let bytes = std::str::from_utf8(GOOD).unwrap().replace(":1,", ":2,");
    assert!(matches!(
        Config::parse(bytes.as_bytes()),
        Err(Error::Format(2.0))
    ));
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
fn each_refusal_says_what_is_wrong_with_the_shared_settings() {
    let good = std::str::from_utf8(GOOD).unwrap();
    let cases = [
        (
            refusal(good.trim_end()),
            "The shared settings must end with a line feed.",
        ),
        (
            refusal(&good.replace("{\"", "{ \"")),
            "The shared settings are not in the exact form that Trail writes.",
        ),
        (
            refusal("[1]\n"),
            "The shared settings must be a JSON object.",
        ),
        (
            refusal(&good.replace("\"format\":1", "\"format\":2")),
            "The shared settings use format 2, which this version of Trail does not support. Update Trail.",
        ),
        (
            refusal(&good.replace("}\n", ",\"z\":1}\n")),
            "The shared settings have a member that Trail does not know.",
        ),
        (
            refusal("{\"format\":1,\"min_key_length\":4}\n"),
            "The shared settings have no valid member `store`.",
        ),
        (
            refusal(&good.replace(&"0".repeat(26), &"0".repeat(25))),
            "The member `store` of the shared settings is not valid.",
        ),
        (
            refusal(&good.replace("\"min_key_length\":4", "\"min_key_length\":13")),
            "The member `min_key_length` of the shared settings is not valid.",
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
        "The minimum key length must be a whole number from 1 to 12."
    );
}
