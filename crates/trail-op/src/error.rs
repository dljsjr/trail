#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Json(#[from] trail_jcs::Error),
    #[error("The change record isn't a JSON object")]
    NotAnObject,
    #[error("Trail data was written by a newer version of Trail")]
    NewerOperation,
    #[error("The change record has unexpected key `{}`", .0.escape_debug())]
    UnknownMember(String),
    #[error("The change record is missing key `{0}`")]
    MissingMember(&'static str),
    #[error("The change record has key `{0}`, which isn't allowed")]
    ForbiddenMember(&'static str),
    #[error("Key `{member}` in the change record isn't {expected}")]
    WrongForm {
        member: &'static str,
        expected: &'static str,
    },
}
