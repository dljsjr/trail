#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("The text isn't valid UTF-8")]
    InvalidUtf8,
    #[error("Couldn't read the JSON")]
    Decode(#[source] serde_json::Error),
    #[error("Key `{}` appears twice", name.escape_debug())]
    DuplicateMember { name: String },
    #[error("The JSON is nested more than {} levels deep", crate::MAX_DEPTH)]
    TooDeep,
    #[error("The JSON isn't in the exact form Trail writes")]
    NotCanonical,
}

impl PartialEq for Error {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::InvalidUtf8, Self::InvalidUtf8)
            | (Self::TooDeep, Self::TooDeep)
            | (Self::NotCanonical, Self::NotCanonical) => true,
            (Self::DuplicateMember { name }, Self::DuplicateMember { name: other }) => {
                name == other
            }
            (Self::Decode(error), Self::Decode(other)) => {
                (error.classify(), error.line(), error.column())
                    == (other.classify(), other.line(), other.column())
            }
            _ => false,
        }
    }
}

impl Eq for Error {}
