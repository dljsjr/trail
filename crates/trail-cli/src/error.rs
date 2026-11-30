use std::{error::Error as StdError, io, iter};

use crate::advice::{Advice, advice};

const BUG: &str = "This is a bug in Trail. Please report it.";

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
    /// Then the hint of each line that has one. A bug is an internal error, as in jj.
    pub fn report(&self) -> String {
        let causes: Vec<_> = iter::successors(self.source(), |&error| error.source()).collect();
        let advice: Vec<_> = iter::once(self as &(dyn StdError + 'static))
            .chain(causes.iter().copied())
            .filter_map(advice)
            .collect();
        let label = if advice.contains(&Advice::Bug) {
            "Internal error"
        } else {
            "Error"
        };
        let mut report = format!("{label}: {self}\n");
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
        for advice in advice {
            let hint = match advice {
                Advice::Hint(hint) => hint,
                Advice::Bug => BUG.to_owned(),
            };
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
    fn a_bug_is_an_internal_error_with_a_hint_to_report_it() {
        let error = Error::Board(trail_board::Error::Store(
            trail_store::Error::EmptyTransaction,
        ));

        assert_eq!(
            error.report(),
            "Internal error: A write needs at least one change\nHint: This is a bug in Trail. Please report it.\n"
        );
    }

    #[test]
    fn output_that_cannot_be_written_names_the_output_and_then_the_reason() {
        let error = Error::Output(io::Error::other("the disk is full"));

        assert_eq!(
            error.report(),
            "Error: Couldn't write the output\nCaused by: the disk is full\n"
        );
    }
}
