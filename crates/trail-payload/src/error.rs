/// A payload of a kind and version this reader supports that is not valid
/// (storage spec 4.1, 15.2 rule 5).
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("The change data is missing key `{0}`")]
    MissingMember(&'static str),
    #[error("The change data has key `{0}`, which isn't allowed")]
    ForbiddenMember(&'static str),
    #[error("The change data has unexpected key `{}`", .0.escape_debug())]
    UnknownMember(String),
    #[error("Only a task can have a project or a parent")]
    NoPlacement,
    #[error("Key `{member}` in the change data isn't {expected}")]
    WrongForm {
        member: &'static str,
        expected: &'static str,
    },
}
