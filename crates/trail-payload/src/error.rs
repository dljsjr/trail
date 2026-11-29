/// A payload of a kind and version this reader supports that is not valid
/// (storage spec 4.1, 15.2 rule 5).
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("The change data has no member `{0}`.")]
    MissingMember(&'static str),
    #[error("The change data must not have the member `{0}`.")]
    ForbiddenMember(&'static str),
    #[error("The change gives a project or a parent to an item that is not a task.")]
    NoPlacement,
    #[error("The member `{member}` of the change data is not {expected}.")]
    WrongForm {
        member: &'static str,
        expected: &'static str,
    },
}

/// Why a payload is not applied: it holds something a later revision
/// defines, or it is corrupt.
pub(crate) enum Reject {
    NotUnderstood,
    Corrupt(Error),
}

impl From<Error> for Reject {
    fn from(error: Error) -> Self {
        Reject::Corrupt(error)
    }
}

pub(crate) type Decode<T> = Result<T, Reject>;
