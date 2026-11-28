/// A payload of a kind and version this reader supports that is not valid
/// (storage spec 4.1, 15.2 rule 5).
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("the member `{0}` is missing")]
    MissingMember(&'static str),
    #[error("the member `{0}` must not be present")]
    ForbiddenMember(&'static str),
    #[error("an entity of this type has no placement")]
    NoPlacement,
    #[error("the member `{member}` is not {expected}")]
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
