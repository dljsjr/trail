#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("The text is not valid UTF-8.")]
    InvalidUtf8,
    #[error("Invalid JSON at byte {offset}: expected {expected}.")]
    Syntax {
        offset: usize,
        expected: &'static str,
    },
    #[error("The escape at byte {offset} is half of a Unicode pair.")]
    LoneSurrogate { offset: usize },
    #[error("The number at byte {offset} is too large.")]
    NumberOutOfRange { offset: usize },
    #[error("The member name {name:?} appears twice.")]
    DuplicateMember { name: String },
    #[error("The JSON has more than {} levels.", crate::MAX_DEPTH)]
    TooDeep,
    #[error("The JSON is not in the exact form that Trail writes.")]
    NotCanonical,
}
