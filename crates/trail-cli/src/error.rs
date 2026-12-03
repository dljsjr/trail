use std::{error::Error as StdError, fmt::Write, io, iter};

use trail_transport::{GitExit, PushRef};

use crate::advice::{Advice, advice};

const BUG: &str = "This is a bug in Trail. Please report it.";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Discover(#[from] trail_discover::Error),
    #[error(transparent)]
    Refusal(#[from] trail_repo_check::Refusal),
    #[error(transparent)]
    Git(#[from] trail_commands_git::Error),
    #[error(transparent)]
    Session(#[from] trail_commands::Error),
    #[error("Couldn't write the output")]
    Output(#[source] io::Error),
}

impl Error {
    /// The message, then its causes in jj's form: one cause after `Caused by: `, several as a numbered list.
    /// Then the hint of each line that has one. A bug is an internal error, as in jj.
    pub fn report(&self) -> String {
        let errors: Vec<_> = iter::successors(self.source(), |&error| error.source()).collect();
        let advice: Vec<_> = iter::once(self as &(dyn StdError + 'static))
            .chain(errors.iter().copied())
            .filter_map(advice)
            .collect();
        let label = if advice.contains(&Advice::Bug) {
            "Internal error"
        } else {
            "Error"
        };
        let mut report = format!("{label}: {self}\n");
        let (git_causes, accepted) = self.git_details(&errors);
        let causes = errors
            .iter()
            .map(ToString::to_string)
            .chain(git_causes)
            .collect::<Vec<_>>();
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
        for line in accepted {
            writeln!(report, "{line}").expect("writing to a string");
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

    fn git_details(&self, errors: &[&(dyn StdError + 'static)]) -> (Vec<String>, Vec<String>) {
        let mut causes = Vec::new();
        let mut accepted = Vec::new();
        if let Error::Git(trail_commands_git::Error::PushRejected { report, .. }) = self {
            for status in &report.refs {
                match status {
                    PushRef::Updated(name) => {
                        accepted.push(format!("Shared Git ref {}.", git_ref(name)))
                    }
                    PushRef::Refused { name, reason, .. } => {
                        causes.push(format!("Git ref {}: {reason}", git_ref(name)))
                    }
                    PushRef::UpToDate(_) => {}
                }
            }
            causes.extend(git_lines(&report.stderr).filter(|line| line.starts_with("remote:")));
        }
        for diagnostic in errors
            .iter()
            .filter_map(|error| error.downcast_ref::<GitExit>())
        {
            causes.extend(git_lines(&diagnostic.stderr));
        }
        (causes, accepted)
    }
}

fn git_lines(bytes: &[u8]) -> impl Iterator<Item = String> + '_ {
    bytes.split(|&byte| byte == b'\n').filter_map(|line| {
        let text = String::from_utf8_lossy(line);
        let text = text.trim_end();
        (!text.is_empty()).then(|| text.to_owned())
    })
}

fn git_ref(bytes: &[u8]) -> String {
    format!("`{}`", String::from_utf8_lossy(bytes).replace('`', "\\`"))
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::Error;

    #[test]
    fn a_bug_is_an_internal_error_with_a_hint_to_report_it() {
        let error = Error::Session(trail_commands::Error::Store(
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
