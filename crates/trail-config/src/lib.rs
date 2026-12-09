use serde::{Deserialize, de::IgnoredAny};
use trail_jcs::{Value, parse_canonical};
use trail_layout::RemoteName;
use trail_nonce::Nonce;

const FORMAT: u64 = 1;
pub const FILE_NAME: &[u8] = b"config.json";

#[derive(Debug, PartialEq, Eq)]
pub struct PushPermit(RemoteName);

impl PushPermit {
    pub fn remote(&self) -> &RemoteName {
        &self.0
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("The Git remote holds different Trail data")]
pub struct ConfigMismatch;

pub fn compare(
    remote: &RemoteName,
    local: Config,
    tracking: Option<Config>,
) -> Result<PushPermit, ConfigMismatch> {
    if let Some(tracking) = tracking {
        local.check_store(tracking)?;
    }
    Ok(PushPermit(remote.clone()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    pub store: Nonce,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    #[serde(rename = "format")]
    _format: IgnoredAny,
    store: String,
}

impl Config {
    pub fn check_store(self, other: Self) -> Result<(), ConfigMismatch> {
        (self == other).then_some(()).ok_or(ConfigMismatch)
    }

    pub fn encode(self) -> Vec<u8> {
        format!("{{\"format\":{FORMAT},\"store\":\"{}\"}}\n", self.store).into_bytes()
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let json = bytes.strip_suffix(b"\n").ok_or(Error::LineFeed)?;
        let Value::Object(object) = parse_canonical(json)? else {
            return Err(Error::Object);
        };
        let Some(Value::Number(format)) = object.get("format") else {
            return Err(Error::Member("format"));
        };
        match format.as_safe_integer() {
            Some(FORMAT) => {}
            Some(newer) if newer > FORMAT => return Err(Error::NewerFormat(newer)),
            _ => return Err(Error::Member("format")),
        }
        let wire: Wire = object.deserialize_as().map_err(|source| {
            // The decoded object has no source positions. Recover them only for a diagnostic.
            let source = serde_json::from_slice::<Wire>(json).err().unwrap_or(source);
            trail_jcs::Error::Decode(source)
        })?;
        Ok(Self {
            store: wire.store.parse()?,
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("config.json doesn't end with a newline")]
    LineFeed,
    #[error(transparent)]
    Json(#[from] trail_jcs::Error),
    #[error("config.json isn't a JSON object")]
    Object,
    #[error("config.json was written by a newer version of Trail (format {0})")]
    NewerFormat(u64),
    #[error("Key `{0}` in config.json is missing or not valid")]
    Member(&'static str),
    #[error("Key `store` in config.json isn't valid")]
    Nonce(#[from] trail_nonce::ParseNonceError),
}
