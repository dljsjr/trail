use std::str::FromStr;

use trail_payload::FieldName;
use trail_recovery::{Recover, Recovery};

mod draft;
mod edit;
mod field;

pub use draft::{Draft, Parent};
pub use edit::{Changes, Edit, plan_resolution_change};
pub use field::{FieldValueError, read_field};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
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
    #[error("Couldn't read the new value of field `{0}`")]
    UnreadableChange(FieldName),
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::UnreadableChange(_) => Some(Recovery::Bug),
            Self::Body
            | Self::ParentRequired
            | Self::ParentForbidden
            | Self::ParentProject
            | Self::ParentKind
            | Self::ResolutionRequired
            | Self::ResolutionOnOpenTask => None,
        }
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
