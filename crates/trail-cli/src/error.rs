use std::{error::Error as StdError, io, iter};

use trail_commands::RejectedEdit;
use trail_layout::DATA_REF;
use trail_recovery::{Recover, Recovery};
use trail_transport::{GitExit, PushStatus};

use crate::advice::{Advice, advice, rejection_advice, warning_advice};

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
    /// Then the advice, if there is some. Rejected task files get one such block each.
    pub fn report(&self) -> String {
        if let Some((edits, change_saved)) = self.rejected() {
            let mut report: String = edits.iter().map(rejected_edit).collect();
            if change_saved {
                report.push_str("Hint: Your change was saved.\n");
            }
            return report;
        }
        let errors = chain(self);
        let git_causes = self.git_details(&errors[1..]);
        let causes = errors[1..]
            .iter()
            .map(ToString::to_string)
            .chain(git_causes)
            .collect::<Vec<_>>();
        let notes = match self {
            Self::Markdown(crate::md::Error::Draft { path, .. }) => {
                vec![format!("Hint: Find the draft at {}.", path.display())]
            }
            _ => Vec::new(),
        };
        block(&self.to_string(), &causes, &notes, advice(self))
    }

    fn rejected(&self) -> Option<(&[RejectedEdit], bool)> {
        match self {
            Error::Session(session) | Error::Git(trail_commands_git::Error::Session(session)) => {
                match session {
                    trail_commands::Error::Rejected {
                        edits,
                        change_saved,
                    } => Some((edits, *change_saved)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn git_details(&self, errors: &[&(dyn StdError + 'static)]) -> Vec<String> {
        let mut causes = Vec::new();
        if let Error::Git(trail_commands_git::Error::PushRejected { report, .. }) = self {
            if let PushStatus::Refused { reason, .. } = &report.status {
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

fn rejected_edit(edit: &RejectedEdit) -> String {
    let errors = chain(&edit.reason);
    let causes: Vec<_> = errors.iter().map(ToString::to_string).collect();
    let restored = match &edit.current {
        Some(current) if *current == edit.path => {
            "The task file shows the stored values again.".to_owned()
        }
        Some(current) => format!(
            "The stored values are now in the task file {}.",
            current.display()
        ),
        None => "Trail no longer writes this task file.".to_owned(),
    };
    let saved = Advice::Hint(format!(
        "{restored} Your edited file is saved in {}.",
        edit.saved.display()
    ));
    let headline = format!(
        "Couldn't import an edit to a task file: {}",
        edit.path.display()
    );
    // A hint about the reason comes before the one about the file.
    let about_reason: Vec<_> = rejection_advice(&edit.reason)
        .map(|hint| format!("Hint: {hint}"))
        .into_iter()
        .collect();
    block(&headline, &causes, &about_reason, Some(saved))
}

/// The report of a warning, in the form of an error's.
pub fn warning(warning: &(dyn StdError + 'static)) -> String {
    let errors = chain(warning);
    let causes: Vec<_> = errors[1..].iter().map(ToString::to_string).collect();
    labeled(
        "Warning",
        &warning.to_string(),
        &causes,
        &[],
        warning_advice(warning),
    )
}

/// The report of a failure. A bug is an internal error, as in jj.
fn block(headline: &str, causes: &[String], notes: &[String], advice: Option<Advice>) -> String {
    let label = if advice == Some(Advice::Bug) {
        "Internal error"
    } else {
        "Error"
    };
    labeled(label, headline, causes, notes, advice)
}

fn labeled(
    label: &str,
    headline: &str,
    causes: &[String],
    notes: &[String],
    advice: Option<Advice>,
) -> String {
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
    for note in notes {
        report.push_str(note);
        report.push('\n');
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
    fn an_edit_found_after_the_change_was_saved_says_that_it_was() {
        let rejected = trail_commands::RejectedEdit {
            path: "/tasks/APP/APP-9dv4.md".into(),
            saved: "/tasks/.rejected/APP-9dv4.1.md".into(),
            reason: trail_commands::FileRefusal::LateEdit,
            current: Some("/tasks/APP/APP-9dv4.md".into()),
        };
        let error = Error::Session(trail_commands::Error::Rejected {
            edits: vec![rejected],
            change_saved: true,
        });

        assert_eq!(
            error.report(),
            "Error: Couldn't import an edit to a task file: /tasks/APP/APP-9dv4.md\nCaused by: The file changed while Trail was writing it\nHint: The task file shows the stored values again. Your edited file is saved in /tasks/.rejected/APP-9dv4.1.md.\nHint: Your change was saved.\n"
        );
    }

    fn late_edit(current: Option<&str>) -> String {
        let rejected = trail_commands::RejectedEdit {
            path: "/tasks/APP/APP-9dv4.md".into(),
            saved: "/tasks/.rejected/APP-9dv4.1.md".into(),
            reason: trail_commands::FileRefusal::LateEdit,
            current: current.map(Into::into),
        };
        Error::Session(trail_commands::Error::Rejected {
            edits: vec![rejected],
            change_saved: false,
        })
        .report()
    }

    #[test]
    fn a_rejected_edit_of_a_file_that_moved_names_where_the_stored_values_are() {
        assert!(late_edit(Some("/tasks/APP/APP-9dv4k.md")).ends_with(
            "\nHint: The stored values are now in the task file /tasks/APP/APP-9dv4k.md. Your edited file is saved in /tasks/.rejected/APP-9dv4.1.md.\n"
        ));
    }

    #[test]
    fn a_rejected_edit_of_a_file_that_trail_no_longer_writes_says_so() {
        assert!(late_edit(None).ends_with(
            "\nHint: Trail no longer writes this task file. Your edited file is saved in /tasks/.rejected/APP-9dv4.1.md.\n"
        ));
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
