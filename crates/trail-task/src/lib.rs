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
    #[error("A task title cannot be empty.")]
    Title,
    #[error(transparent)]
    TitleLine(#[from] trail_text::Multiline),
    #[error("A task description cannot contain the character \\r. Use \\n alone for a line break.")]
    Body,
    #[error("Only a subtask has a parent, and every subtask needs one.")]
    ParentRequired,
    #[error("A subtask must be in the same project as its parent.")]
    ParentProject,
    #[error("The parent of a subtask must be a task or a bug.")]
    ParentKind,
    #[error(
        "A completed task needs a resolution. Use `trail task complete <task> --resolution DONE`."
    )]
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
