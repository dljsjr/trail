#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("the record is not canonical I-JSON: {0}")]
    Json(#[from] trail_jcs::Error),
    #[error("the record is not a JSON object")]
    NotAnObject,
    #[error("the member `{0}` is missing")]
    MissingMember(&'static str),
    #[error("the member `{0}` must not be present")]
    ForbiddenMember(&'static str),
    #[error("the member `{member}` is not {expected}")]
    WrongForm {
        member: &'static str,
        expected: &'static str,
    },
}
