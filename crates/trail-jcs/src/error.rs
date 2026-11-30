#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("The text isn't valid UTF-8")]
    InvalidUtf8,
    #[error("Invalid JSON at byte {offset}: expected {expected}")]
    Syntax {
        offset: usize,
        expected: &'static str,
    },
    #[error("The \\u escape at byte {offset} is half of a surrogate pair")]
    LoneSurrogate { offset: usize },
    #[error("The number at byte {offset} is too large")]
    NumberOutOfRange { offset: usize },
    #[error("Key `{}` appears twice", name.escape_debug())]
    DuplicateMember { name: String },
    #[error("The JSON is nested more than {} levels deep", crate::MAX_DEPTH)]
    TooDeep,
    #[error("The JSON isn't in the exact form Trail writes")]
    NotCanonical,
}
