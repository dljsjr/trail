use std::str::FromStr;

use trail_text::OneLine;

mod draft;
mod edit;

pub use draft::Draft;
pub use edit::{Changes, Edit, Patch};

fn field(name: &str) -> trail_payload::FieldName {
    name.parse().expect("known field names are valid")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Title(OneLine);

impl Title {
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("a task title must be one nonempty line")]
    Title,
    #[error("invalid task title")]
    TitleLine(#[from] trail_text::Multiline),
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
        if text.is_empty() {
            return Err(Error::Title);
        }
        Ok(Self(OneLine::try_from(text.to_owned())?))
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
