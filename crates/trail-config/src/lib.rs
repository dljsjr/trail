use trail_jcs::{Value, parse_canonical};
use trail_nonce::Nonce;

const FORMAT: u64 = 1;
pub const FILE_NAME: &[u8] = b"config.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MinKeyLength(u8);

impl MinKeyLength {
    pub fn get(self) -> u8 {
        self.0
    }
}

impl Default for MinKeyLength {
    fn default() -> Self {
        Self(4)
    }
}

impl TryFrom<u8> for MinKeyLength {
    type Error = KeyLengthError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        (1..=12)
            .contains(&value)
            .then_some(Self(value))
            .ok_or(KeyLengthError)
    }
}

#[derive(Debug, thiserror::Error)]
#[error("the minimum key length must be an integer from 1 to 12")]
pub struct KeyLengthError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    pub min_key_length: MinKeyLength,
    pub store: Nonce,
}

impl Config {
    pub fn encode(self) -> Vec<u8> {
        format!(
            "{{\"format\":{FORMAT},\"min_key_length\":{},\"store\":\"{}\"}}\n",
            self.min_key_length.get(),
            self.store
        )
        .into_bytes()
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let json = bytes.strip_suffix(b"\n").ok_or(Error::LineFeed)?;
        let Value::Object(object) = parse_canonical(json)? else {
            return Err(Error::Object);
        };
        let Some(Value::Number(format)) = object.get("format") else {
            return Err(Error::Member("format"));
        };
        if format.as_safe_integer() != Some(FORMAT) {
            return Err(Error::Format(format.as_f64()));
        }
        let Some(Value::Number(length)) = object.get("min_key_length") else {
            return Err(Error::Member("min_key_length"));
        };
        let min_key_length = length
            .as_safe_integer()
            .and_then(|value| u8::try_from(value).ok())
            .ok_or(KeyLengthError)?;
        let min_key_length = MinKeyLength::try_from(min_key_length)?;
        let Some(Value::String(store)) = object.get("store") else {
            return Err(Error::Member("store"));
        };
        if object.iter().count() != 3 {
            return Err(Error::ExtraMember);
        }
        Ok(Self {
            min_key_length,
            store: store.parse()?,
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("shared config must end with a line feed")]
    LineFeed,
    #[error("shared config is not canonical JSON")]
    Json(#[from] trail_jcs::Error),
    #[error("shared config must be a JSON object")]
    Object,
    #[error("shared config uses unsupported format {0}")]
    Format(f64),
    #[error("shared config has an unknown member")]
    ExtraMember,
    #[error("shared config has a missing or invalid {0} member")]
    Member(&'static str),
    #[error("shared config has an invalid store nonce")]
    Nonce(#[from] trail_nonce::ParseNonceError),
    #[error("shared config has an invalid minimum key length")]
    KeyLength(#[from] KeyLengthError),
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn parses_a_format_one_config() {
        let config = Config::parse(GOOD).unwrap();
        assert_eq!(config.min_key_length, MinKeyLength(4));
        assert_eq!(config.store.to_string(), "00000000000000000000000000");
    }
}
