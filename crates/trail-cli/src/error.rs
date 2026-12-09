use std::{error::Error as StdError, io, iter};

use trail_layout::DATA_REF;
use trail_recovery::{Recover, Recovery};
use trail_transport::{GitExit, PushStatus};

use crate::advice::{Advice, advice, warning_advice};

const BUG: &str = "This is a bug in Trail. Please report it.";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Repository(#[from] trail_repository::Error),
    #[error(transparent)]
    Git(#[from] trail_commands_git::Error),
    #[error(transparent)]
    Session(#[from] trail_commands::Error),
    #[error(transparent)]
    Format(#[from] trail_output::JsonError),
    #[error("Couldn't write the output")]
    Output(#[source] io::Error),
    #[error(transparent)]
    LegacySource(#[from] trail_legacy::Error),
    #[error(transparent)]
    Markdown(#[from] crate::md::Error),
    #[error(transparent)]
    Skill(#[from] crate::skill::Error),
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::Git(error) => error.recovery(),
            Self::Session(error) => error.recovery(),
            Self::Markdown(error) => error.recovery(),
            Self::Format(_) => Some(Recovery::Bug),
            Self::LegacySource(trail_legacy::Error::Git(error)) => error.recovery(),
            Self::Repository(_) | Self::Output(_) | Self::LegacySource(_) | Self::Skill(_) => None,
        }
    }
}

impl Error {
    /// The message, then its causes in jj's form: one cause after `Caused by: `, several as a numbered list.
    /// Then the advice, if there is some.
    pub fn report(&self) -> String {
        let errors = chain(self);
        let git_causes = self.git_details(&errors[1..]);
        let causes = errors[1..]
            .iter()
            .map(ToString::to_string)
            .chain(git_causes)
            .collect::<Vec<_>>();
        let mut report = block(&self.to_string(), &causes, advice(self));
        if let Self::Markdown(crate::md::Error::Draft { path, .. }) = self {
            report.push_str(&format!("Hint: Find the draft at {}.\n", path.display()));
        }
        report
    }

    fn git_details(&self, errors: &[&(dyn StdError + 'static)]) -> Vec<String> {
        let mut causes = Vec::new();
        if let Error::Git(trail_commands_git::Error::PushRejected { report, .. }) = self {
            if let PushStatus::Refused {
                reason,
                destination,
                ..
            } = &report.status
            {
                if let Some(destination) = destination {
                    causes.push(format!(
                        "Couldn't push to this URL: {}",
                        destination.escape_debug()
                    ));
                }
                causes.push(format!("Git ref `{DATA_REF}`: {reason}"));
            }
            causes.extend(git_lines(&report.stderr).filter(|line| line.starts_with("remote:")));
        }
        for diagnostic in errors
            .iter()
            .filter_map(|error| error.downcast_ref::<GitExit>())
        {
            causes.extend(git_lines(&diagnostic.stderr));
        }
        causes
    }
}

/// The error and then each of its causes.
fn chain<'a>(error: &'a (dyn StdError + 'static)) -> Vec<&'a (dyn StdError + 'static)> {
    iter::successors(Some(error), |&error| error.source()).collect()
}

/// The report of a warning, in the form of an error's.
pub fn warning(warning: &(dyn StdError + 'static)) -> String {
    let errors = chain(warning);
    let causes: Vec<_> = errors[1..].iter().map(ToString::to_string).collect();
    labeled(
        "Warning",
        &warning.to_string(),
        &causes,
        warning_advice(warning),
    )
}

/// The report of a failure. A bug is an internal error, as in jj.
fn block(headline: &str, causes: &[String], advice: Option<Advice>) -> String {
    let label = if advice == Some(Advice::Bug) {
        "Internal error"
    } else {
        "Error"
    };
    labeled(label, headline, causes, advice)
}

fn labeled(label: &str, headline: &str, causes: &[String], advice: Option<Advice>) -> String {
    let mut report = format!("{label}: {headline}\n");
    match causes {
        [] => {}
        [cause] => report.push_str(&format!("Caused by: {cause}\n")),
        causes => {
            report.push_str("Caused by:\n");
            for (number, cause) in causes.iter().enumerate() {
                report.push_str(&format!("{}: {cause}\n", number + 1));
            }
        }
    }
    if let Some(advice) = advice {
        let hint = match advice {
            Advice::Hint(hint) => hint,
            Advice::Bug => BUG.to_owned(),
        };
        report.push_str(&format!("Hint: {hint}\n"));
    }
    report
}

fn git_lines(bytes: &[u8]) -> impl Iterator<Item = String> + '_ {
    bytes.split(|&byte| byte == b'\n').filter_map(|line| {
        let text = String::from_utf8_lossy(line);
        let text = text.trim_end();
        (!text.is_empty()).then(|| text.to_owned())
    })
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
