use std::{error::Error as StdError, io};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Arguments(String),
    #[error(transparent)]
    ProjectText(#[from] trail_project::Multiline),
    #[error(transparent)]
    Discover(#[from] trail_discover::Error),
    #[error(transparent)]
    Refusal(#[from] trail_repo_check::Refusal),
    #[error(transparent)]
    Git(#[from] trail_board_git::Error),
    #[error(transparent)]
    Board(#[from] trail_board::Error),
    #[error("cannot write the result")]
    Output(#[source] io::Error),
}

impl Error {
    /// Usage errors exit with 2 and every other kind with 1 (SDD 10).
    pub fn exit_status(&self) -> u8 {
        match self {
            Self::Arguments(_) | Self::ProjectText(_) => 2,
            _ => 1,
        }
    }

    /// The message, then each cause on its own line.
    pub fn report(&self) -> String {
        let mut report = format!("Error: {self}\n");
        let mut cause = self.source();
        while let Some(error) = cause {
            report.push_str(&format!("Caused by: {error}\n"));
            cause = error.source();
        }
        report
    }
}

impl From<clap::Error> for Error {
    fn from(error: clap::Error) -> Self {
        let message = error.to_string();
        Self::Arguments(
            message
                .strip_prefix("error: ")
                .unwrap_or(&message)
                .trim_end()
                .to_owned(),
        )
    }
}
