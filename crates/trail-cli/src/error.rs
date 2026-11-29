use std::{error::Error as StdError, io};

#[derive(Debug, thiserror::Error)]
pub enum Error {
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
