use std::{error::Error as StdError, io};

use clap::error::{ContextKind, ContextValue, ErrorKind};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Arguments(String),
    #[error(transparent)]
    Discover(#[from] trail_discover::Error),
    #[error(transparent)]
    Refusal(#[from] trail_repo_check::Refusal),
    #[error(transparent)]
    Git(#[from] trail_board_git::Error),
    #[error(transparent)]
    Board(#[from] trail_board::Error),
    #[error("Trail cannot write its result.")]
    Output(#[source] io::Error),
}

impl Error {
    /// Usage errors exit with 2 and every other kind with 1 (SDD 10).
    pub fn exit_status(&self) -> u8 {
        match self {
            Self::Arguments(_) => 2,
            _ => 1,
        }
    }

    /// The message, then each cause on its own line.
    pub fn report(&self) -> String {
        let mut report = format!("Error: {self}\n");
        let mut cause = self.source();
        while let Some(error) = cause {
            report.push_str(&format!("Cause: {error}\n"));
            cause = error.source();
        }
        report
    }
}

impl From<clap::Error> for Error {
    fn from(error: clap::Error) -> Self {
        Self::Arguments(match rejected_value(&error) {
            Some(message) => message,
            None => capitalized(error.to_string().trim_end()),
        })
    }
}

/// clap shows the rejected value and then the parser's message, which names the value too, so the report names the argument and gives the parser's message alone.
fn rejected_value(error: &clap::Error) -> Option<String> {
    if error.kind() != ErrorKind::ValueValidation {
        return None;
    }
    let Some(ContextValue::String(argument)) = error.get(ContextKind::InvalidArg) else {
        return None;
    };
    let mut message = format!("The value for {argument} is not valid.");
    let mut cause = error.source();
    while let Some(reason) = cause {
        message.push_str(&format!(" {reason}"));
        cause = reason.source();
    }
    Some(message)
}

fn capitalized(message: &str) -> String {
    let message = message.strip_prefix("error: ").unwrap_or(message);
    let mut chars = message.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}
