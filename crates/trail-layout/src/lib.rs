use std::{fmt, str::FromStr};

use trail_id::EntityId;
use trail_name_grammar::TypeName;
use trail_object_id::ObjectId;
use trail_op::EntityType;

pub const STORE_REF_PREFIX: &str = "refs/trail/";

/// Where fetches put the refs of remotes (storage spec 9.6).
pub const TRACKING_ROOT: &str = "refs/trail-remotes/";

/// The commit at each entity ref, if the ref exists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Tips {
    pub identities: Option<ObjectId>,
    pub tasks: Option<ObjectId>,
    pub projects: Option<ObjectId>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RemoteName(String);

impl RemoteName {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn tracking_prefix(&self) -> String {
        format!("{TRACKING_ROOT}{self}/")
    }

    /// The remote whose copy of a ref the tracking ref `name`, a name under
    /// [`TRACKING_ROOT`], is.
    pub fn of_tracking_ref(name: &str) -> Result<Self, RemoteNameError> {
        name.strip_prefix(TRACKING_ROOT)
            .and_then(|rest| rest.split_once('/'))
            .ok_or(RemoteNameError)?
            .0
            .parse()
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreRef {
    Config,
    Entity(EntityType),
}

impl StoreRef {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Config => "refs/trail/config",
            Self::Entity(EntityType::Task) => "refs/trail/tasks",
            Self::Entity(EntityType::Project) => "refs/trail/projects",
            Self::Entity(EntityType::Identity) => "refs/trail/identities",
        }
    }
}

impl fmt::Display for StoreRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

pub fn entity_path(entity_type: EntityType, id: EntityId) -> [String; 4] {
    let id = id.to_string();
    [
        entity_type.as_str().to_owned(),
        id[..1].to_owned(),
        id[1..2].to_owned(),
        id,
    ]
}

pub fn type_directory(expected: EntityType, name: &[u8]) -> Result<(), Error> {
    let name = String::from_utf8_lossy(name);
    let ty: TypeName = name
        .parse()
        .map_err(|_| Error::TypeDirectory(name.into_owned()))?;
    match EntityType::from_name(ty.as_str()) {
        Some(known) if known == expected => Ok(()),
        Some(known) => Err(Error::WrongType(known)),
        None => Err(Error::NewerDirectory),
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
    #[error("The `{}` directory is on the wrong Git ref", .0.as_str())]
    WrongType(EntityType),
    #[error("Trail data was written by a newer version of Trail")]
    NewerDirectory,
    #[error("`{}` isn't an item directory, or it's in the wrong place", .0.escape_debug())]
    EntityDirectory(String),
}
