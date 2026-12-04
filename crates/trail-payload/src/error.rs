/// A payload of a kind and version this reader supports that is not valid. A
/// writer never adds to a version that exists, so this is damage and not data
/// from a newer Trail.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("The change data is missing key `{0}`")]
    MissingMember(&'static str),
    #[error("The change data has key `{0}`, which isn't allowed")]
    ForbiddenMember(&'static str),
    #[error(transparent)]
    Json(#[from] trail_jcs::Error),
    #[error("Key `{member}` in the change data isn't {expected}")]
    WrongForm {
        member: &'static str,
        expected: &'static str,
    },
}
