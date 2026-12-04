mod title;

pub use title::{InvalidTitle, Title};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OneLine(String);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("must be a single line")]
pub struct Multiline;

impl TryFrom<String> for OneLine {
    type Error = Multiline;

    fn try_from(text: String) -> Result<Self, Multiline> {
        if text.contains(['\r', '\n']) {
            return Err(Multiline);
        }
        Ok(Self(text))
    }
}

impl std::str::FromStr for OneLine {
    type Err = Multiline;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::try_from(text.to_owned())
    }
}

impl OneLine {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<OneLine> for String {
    fn from(line: OneLine) -> Self {
        line.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_error_is_clap_s_lowercase_rule() {
        assert_eq!(Multiline.to_string(), "must be a single line");
    }

    #[test]
    fn only_cr_and_lf_split_a_line() {
        for line in ["", " café ", "a\u{2028}b"] {
            assert_eq!(OneLine::try_from(line.to_owned()).unwrap().as_str(), line);
        }
        for line in ["a\rb", "a\nb", "a\r\nb"] {
            assert_eq!(OneLine::try_from(line.to_owned()), Err(Multiline));
        }
    }
}
