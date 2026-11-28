use trail_jcs::{Number, Object, Value, canonicalize_object, parse_canonical};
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
        let integer = |n| Value::Number(Number::from_safe_integer(n).unwrap());
        let object = Object::new([
            ("format".to_owned(), integer(FORMAT)),
            (
                "min_key_length".to_owned(),
                integer(self.min_key_length.get().into()),
            ),
            ("store".to_owned(), Value::String(self.store.to_string())),
        ])
        .expect("config member names are distinct");
        let mut bytes = canonicalize_object(&object).expect("config has no nested objects");
        bytes.push(b'\n');
        bytes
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
