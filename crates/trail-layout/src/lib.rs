use std::{fmt, str::FromStr};

use trail_id::EntityId;
use trail_name_grammar::TypeName;
use trail_op::{EntityType, NewerData};

pub const STORE_REF_PREFIX: &str = "refs/trail/";
pub const DATA_REF: &str = "refs/trail/data";

/// Where fetches put the refs of remotes. It is outside `refs/remotes/`, which
/// jj imports and later deletes from.
pub const TRACKING_ROOT: &str = "refs/trail-remotes/";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RemoteName(String);

impl RemoteName {
    pub fn origin() -> Self {
        Self("origin".to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn tracking_prefix(&self) -> String {
        format!("{TRACKING_ROOT}{self}/")
    }

    pub fn tracking_ref(&self) -> String {
        format!("{}data", self.tracking_prefix())
    }

    pub fn of_tracking_ref(name: &str) -> Option<Result<Self, RemoteNameError>> {
        let (remote, suffix) = name.strip_prefix(TRACKING_ROOT)?.split_once('/')?;
        (suffix == "data").then(|| remote.parse())
    }
}

impl FromStr for RemoteName {
    type Err = RemoteNameError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        if name.is_empty()
            || name.starts_with(['-', '.'])
            || name.contains("..")
            || name.ends_with(".lock")
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        {
            return Err(RemoteNameError);
        }
        Ok(Self(name.to_owned()))
    }
}

impl fmt::Display for RemoteName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, thiserror::Error)]
#[error(
    "must be nonempty and use only ASCII letters, digits, '.', '_' or '-'; a leading '-' or '.', '..', and a trailing '.lock' aren't allowed"
)]
pub struct RemoteNameError;

pub struct EntityPath {
    entity_type: EntityType,
    id: String,
}

impl EntityPath {
    pub fn components(&self) -> [&str; 4] {
        [
            self.entity_type.as_str(),
            &self.id[..1],
            &self.id[1..2],
            &self.id,
        ]
    }
}

pub fn entity_path(entity_type: EntityType, id: EntityId) -> EntityPath {
    EntityPath {
        entity_type,
        id: id.to_string(),
    }
}

pub fn type_directory(name: &[u8]) -> Result<EntityType, Error> {
    let name = String::from_utf8_lossy(name);
    if let Some(entity_type) = EntityType::from_name(&name) {
        Ok(entity_type)
    } else if TypeName::is_valid(&name) {
        Err(NewerData.into())
    } else {
        Err(Error::TypeDirectory(name.into_owned()))
    }
}

pub fn parse_entity_directory(shards: [&[u8]; 2], name: &[u8]) -> Result<EntityId, Error> {
    let invalid = || Error::EntityDirectory(String::from_utf8_lossy(name).into_owned());
    let id: EntityId = std::str::from_utf8(name)
        .map_err(|_| invalid())?
        .parse()
        .map_err(|_| invalid())?;
    if shards != [&name[..1], &name[1..2]] {
        return Err(invalid());
    }
    Ok(id)
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Unexpected directory `{}`", .0.escape_debug())]
    TypeDirectory(String),
    #[error(transparent)]
    NewerDirectory(#[from] NewerData),
    #[error("`{}` isn't an item directory, or it's in the wrong place", .0.escape_debug())]
    EntityDirectory(String),
}
