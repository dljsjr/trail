use std::str::FromStr;

use trail_one_line::OneLine;

mod draft;
mod edit;
mod field;

pub use draft::Draft;
pub use edit::{Changes, Edit, Patch, plan_resolution_change};
pub use field::{FieldValueError, read_field};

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
    #[error("can't be empty")]
    Title,
    #[error(transparent)]
    TitleLine(#[from] trail_one_line::Multiline),
    #[error("can't contain carriage returns (\\r); use \\n line breaks")]
    Body,
    #[error("A subtask needs a parent")]
    ParentRequired,
    #[error("Only a subtask can have a parent")]
    ParentForbidden,
    #[error("A subtask must be in the same project as its parent")]
    ParentProject,
    #[error("A subtask's parent must be a task or a bug, not another subtask")]
    ParentKind,
    #[error("A completed task needs a resolution")]
    ResolutionRequired,
    #[error("An open task can't have a resolution")]
    ResolutionOnOpenTask,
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
