use std::{fmt, str::FromStr};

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

#[derive(Debug, PartialEq, Eq)]
pub struct InvalidProjectKey(String);

impl fmt::Display for InvalidProjectKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:?} is not a valid project key. Use 2 to 16 uppercase letters or digits, and start with a letter.",
            self.0
        )
    }
}

impl std::error::Error for InvalidProjectKey {}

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
            Err(InvalidProjectKey(input.to_owned()))
        }
    }
}
