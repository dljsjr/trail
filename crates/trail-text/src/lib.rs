#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OneLine(String);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("use one line of text without carriage returns or line feeds")]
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
