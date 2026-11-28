use std::fmt;

use trail_id::EntityId;
use trail_name::TypeName;
use trail_op::EntityType;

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

pub fn entity_path(entity_type: &TypeName, id: EntityId) -> [String; 4] {
    let id = id.to_string();
    [
        entity_type.to_string(),
        id[..1].to_owned(),
        id[1..2].to_owned(),
        id,
    ]
}

pub fn type_directory(expected: EntityType, name: &[u8]) -> Result<TypeName, Error> {
    let name = std::str::from_utf8(name).map_err(|_| Error::TypeDirectory(name.to_vec()))?;
    let ty = name
        .parse()
        .map_err(|_| Error::TypeDirectory(name.as_bytes().to_vec()))?;
    if EntityType::from_name(name).is_some_and(|known| known != expected) {
        return Err(Error::WrongType(ty));
    }
    Ok(ty)
}

pub fn parse_entity_directory(shards: [&[u8]; 2], name: &[u8]) -> Result<EntityId, Error> {
    let invalid = || Error::EntityDirectory(name.to_vec());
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
    #[error("invalid entity type directory {0:?}")]
    TypeDirectory(Vec<u8>),
    #[error("the {0} directory belongs on another entity ref")]
    WrongType(TypeName),
    #[error("invalid or misplaced entity directory {0:?}")]
    EntityDirectory(Vec<u8>),
}
