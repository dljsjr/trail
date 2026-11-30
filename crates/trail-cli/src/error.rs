use std::{error::Error as StdError, io, iter};

use crate::hint::hint;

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
    #[error("Couldn't write the output")]
    Output(#[source] io::Error),
}

impl Error {
    /// The message, then its causes in jj's form: one cause after `Caused by: `, several as a numbered list.
    /// Then the hint of each line that has one.
    pub fn report(&self) -> String {
        let mut report = format!("Error: {self}\n");
        let causes: Vec<_> = iter::successors(self.source(), |&error| error.source()).collect();
        match causes.as_slice() {
            [] => {}
            [cause] => report.push_str(&format!("Caused by: {cause}\n")),
            causes => {
                report.push_str("Caused by:\n");
                for (number, cause) in causes.iter().enumerate() {
                    report.push_str(&format!("{}: {cause}\n", number + 1));
                }
            }
        }
        let lines = iter::once(self as &(dyn StdError + 'static)).chain(causes);
        for hint in lines.filter_map(hint) {
            report.push_str(&format!("Hint: {hint}\n"));
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::Error;

    #[test]
    fn output_that_cannot_be_written_names_the_output_and_then_the_reason() {
        let error = Error::Output(io::Error::other("the disk is full"));

        assert_eq!(
            error.report(),
            "Error: Couldn't write the output\nCaused by: the disk is full\n"
        );
    }
}
