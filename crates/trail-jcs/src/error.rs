#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("not valid UTF-8")]
    InvalidUtf8,
    #[error("not valid JSON at byte {offset}: expected {expected}")]
    Syntax {
        offset: usize,
        expected: &'static str,
    },
    #[error("a surrogate escape at byte {offset} has no partner")]
    LoneSurrogate { offset: usize },
    #[error("the number at byte {offset} is not a finite double")]
    NumberOutOfRange { offset: usize },
    #[error("the member name {name:?} occurs twice in one object")]
    DuplicateMember { name: String },
    #[error("nested deeper than {} levels", crate::parse::MAX_DEPTH)]
    TooDeep,
    #[error("not the canonical serialization of the value it holds")]
    NotCanonical,
}
