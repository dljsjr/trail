use std::{fmt, str::FromStr};

use trail_id::EntityId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectRef {
    Key(ProjectKey),
    Id(EntityId),
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("must be a project key or a full project ID")]
pub struct InvalidProjectRef;

impl FromStr for ProjectRef {
    type Err = InvalidProjectRef;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        input
            .parse()
            .map(Self::Key)
            .or_else(|_| input.parse().map(Self::Id).map_err(|_| InvalidProjectRef))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectKey(String);

impl ProjectKey {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProjectKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("must be 2 to 16 uppercase letters or digits, starting with a letter")]
pub struct InvalidProjectKey;

pub(crate) fn is_project_key(input: &str) -> bool {
    (2..=16).contains(&input.len())
        && input.as_bytes()[0].is_ascii_uppercase()
        && input.as_bytes()[1..]
            .iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

impl FromStr for ProjectKey {
    type Err = InvalidProjectKey;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        if is_project_key(input) {
            Ok(Self(input.to_owned()))
        } else {
            Err(InvalidProjectKey)
        }
    }
}
