use std::str::FromStr;

use trail_one_line::{Multiline, OneLine};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Title(OneLine);

impl Title {
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidTitle {
    #[error("can't be empty")]
    Empty,
    #[error(transparent)]
    Line(#[from] Multiline),
}

impl FromStr for Title {
    type Err = InvalidTitle;

    fn from_str(text: &str) -> Result<Self, InvalidTitle> {
        if text.is_empty() {
            return Err(InvalidTitle::Empty);
        }
        Ok(Self(text.parse()?))
    }
}
