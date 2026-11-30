/// A payload of a kind and version this reader supports that is not valid
/// (storage spec 4.1, 15.2 rule 5).
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("The change data is missing key `{0}`")]
    MissingMember(&'static str),
    #[error("The change data has key `{0}`, which isn't allowed")]
    ForbiddenMember(&'static str),
    #[error("Only a task can have a project or a parent")]
    NoPlacement,
    #[error("Key `{member}` in the change data isn't {expected}")]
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
