use std::str::FromStr;

mod draft;

pub use draft::Draft;

fn field(name: &str) -> trail_payload::FieldName {
    name.parse().expect("known field names are valid")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Title(String);

impl Title {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("a task title must be one nonempty line")]
    Title,
    #[error("a task body must not contain carriage returns. Use line feeds.")]
    Body,
    #[error("only a subtask has a parent, and every subtask needs one")]
    ParentRequired,
    #[error("a subtask must be in its parent's project")]
    ParentProject,
    #[error("a subtask must have a top-level task or bug as its parent")]
    ParentKind,
    #[error("a closed task needs a resolution. Use task complete.")]
    ResolutionRequired,
}

impl FromStr for Title {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        if text.is_empty() || text.contains(['\r', '\n']) {
            return Err(Error::Title);
        }
        Ok(Self(text.to_owned()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Body(String);

impl Body {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Body {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        if text.contains('\r') {
            return Err(Error::Body);
        }
        Ok(Self(text.to_owned()))
    }
}
