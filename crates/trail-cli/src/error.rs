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
    #[error("Cannot write the output.")]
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
        Self::Arguments(match error.kind() {
            ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand | ErrorKind::MissingSubcommand => {
                "A command is required. Use --help to see the commands.".to_owned()
            }
            _ => rejected_value(&error).unwrap_or_else(|| summary(&error)),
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

/// clap follows its message with tips, a usage block, and a pointer to `--help`, each after a blank line. A usage error is one line, so only the first paragraph stays.
fn summary(error: &clap::Error) -> String {
    let text = error.to_string();
    let paragraph = text.split("\n\n").next().unwrap_or_default();
    let message = paragraph.strip_prefix("error: ").unwrap_or(paragraph);
    let line: Vec<_> = message.lines().map(str::trim).collect();
    capitalized(&line.join(" "))
}

fn capitalized(message: &str) -> String {
    let mut chars = message.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}
