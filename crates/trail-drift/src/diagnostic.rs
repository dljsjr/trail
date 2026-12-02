use std::{error::Error, fmt, str::FromStr};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusalKind {
    Encoding,
    Page,
    Edit,
    MissingBase,
    MissingTarget,
    NewerTarget,
}

impl RefusalKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Encoding => "encoding",
            Self::Page => "page",
            Self::Edit => "edit",
            Self::MissingBase => "missing_base",
            Self::MissingTarget => "missing_target",
            Self::NewerTarget => "newer_target",
        }
    }
}

impl FromStr for RefusalKind {
    type Err = UnknownRefusalKind;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        [
            Self::Encoding,
            Self::Page,
            Self::Edit,
            Self::MissingBase,
            Self::MissingTarget,
            Self::NewerTarget,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == text)
        .ok_or(UnknownRefusalKind)
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("Unknown reason for holding the file")]
pub struct UnknownRefusalKind;

/// A held file's reason, without the labels the CLI adds around its causes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub kind: RefusalKind,
    head: Message,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{text}")]
struct Message {
    text: String,
    #[source]
    cause: Option<Box<Message>>,
}

impl Diagnostic {
    pub fn capture(kind: RefusalKind, error: &(dyn Error + 'static)) -> Self {
        let mut cause = error.source();
        let mut causes = Vec::new();
        while let Some(error) = cause {
            causes.push(error.to_string());
            cause = error.source();
        }
        Self::new(kind, error.to_string(), causes)
    }

    pub fn new(kind: RefusalKind, message: String, causes: Vec<String>) -> Self {
        let cause = causes
            .into_iter()
            .rfold(None, |cause, text| Some(Box::new(Message { text, cause })));
        Self {
            kind,
            head: Message {
                text: message,
                cause,
            },
        }
    }

    pub fn messages(&self) -> impl Iterator<Item = &str> {
        std::iter::successors(Some(&self.head), |message| message.cause.as_deref())
            .map(|message| message.text.as_str())
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.head, f)
    }
}

impl Error for Diagnostic {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.head.source()
    }
}
