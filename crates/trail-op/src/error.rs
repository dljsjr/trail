#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("The change record is not in the exact form that Trail writes.")]
    Json(#[from] trail_jcs::Error),
    #[error("The change record is not a JSON object.")]
    NotAnObject,
    #[error("The change record has no member `{0}`.")]
    MissingMember(&'static str),
    #[error("The change record must not have the member `{0}`.")]
    ForbiddenMember(&'static str),
    #[error("The member `{member}` of the change record is not {expected}.")]
    WrongForm {
        member: &'static str,
        expected: &'static str,
    },
}
