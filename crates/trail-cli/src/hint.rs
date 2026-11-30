//! The hint that follows a line of a report. Hints live here, not in the
//! crates that raise the errors, so that no lower crate names a command.

use std::error::Error as StdError;

use trail_keys::ResolveError;
use trail_repo_check::Refusal;

use crate::Error;

const UPDATE_TRAIL: &str = "Update Trail.";

/// The hint for one link of an error chain, if it has one. A transparent
/// variant shows its inner error's message, so its hint is the inner one's.
pub fn hint(error: &(dyn StdError + 'static)) -> Option<String> {
    if let Some(error) = error.downcast_ref::<Error>() {
        return cli(error);
    }
    if let Some(error) = error.downcast_ref::<trail_render::Error>() {
        return render(error);
    }
    if let Some(error) = error.downcast_ref::<trail_backend_gix::Error>() {
        return backend(error);
    }
    None
}

fn cli(error: &Error) -> Option<String> {
    match error {
        Error::Discover(_) | Error::Output(_) => None,
        Error::Refusal(refusal) => match refusal {
            Refusal::Reftable(_) => {
                Some("Convert it with `git refs migrate --ref-format=files`.".to_owned())
            }
            Refusal::ObjectFormat { .. } | Refusal::Config { .. } => None,
        },
        Error::Git(error) => board_git(error),
        Error::Board(error) => board(error),
    }
}

fn board_git(error: &trail_board_git::Error) -> Option<String> {
    match error {
        trail_board_git::Error::GitConfig(_) => None,
        trail_board_git::Error::Backend(error) => backend(error),
        trail_board_git::Error::Store(error) => store(error),
        trail_board_git::Error::Board(error) => board(error),
    }
}

fn board(error: &trail_board::Error) -> Option<String> {
    match error {
        trail_board::Error::Store(error) => store(error),
        trail_board::Error::ProjectNotFound(_) => {
            Some("Run `trail project list` to see the projects.".to_owned())
        }
        trail_board::Error::EmptyUpdate => {
            Some("Give at least one field to change, such as `--status` or `--title`.".to_owned())
        }
        trail_board::Error::NewerData(_) => Some("Update Trail to change this task.".to_owned()),
        trail_board::Error::Resolve(ResolveError::NotFound(_)) => {
            Some("Run `trail task list` to see the tasks.".to_owned())
        }
        trail_board::Error::Resolve(ResolveError::Ambiguous { candidates, .. }) => {
            let lines: String = candidates.iter().map(|id| format!("\n  {id}")).collect();
            Some(format!(
                "Use more characters of the ID. These tasks match:{lines}"
            ))
        }
        trail_board::Error::CheckRender(error) => hint(error.as_ref()),
        trail_board::Error::Task(error) => task(error),
        _ => None,
    }
}

fn store(error: &trail_store::Error) -> Option<String> {
    match error {
        trail_store::Error::MissingConfig => Some("Run `trail init` to set it up.".to_owned()),
        trail_store::Error::NewerConfig(_) => Some(UPDATE_TRAIL.to_owned()),
        trail_store::Error::RefMoved { .. } => Some("Run the command again.".to_owned()),
        trail_store::Error::Backend(error) => hint(error.as_ref()),
        _ => None,
    }
}

fn task(error: &trail_task::Error) -> Option<String> {
    let hint = match error {
        trail_task::Error::ParentRequired => "Add `--parent <task>`.",
        trail_task::Error::ParentForbidden => "Leave out `--kind`, or use `--kind SUBTASK`.",
        trail_task::Error::ResolutionRequired => {
            "Use `trail task complete <task> --resolution DONE` instead."
        }
        _ => return None,
    };
    Some(hint.to_owned())
}

fn backend(error: &trail_backend_gix::Error) -> Option<String> {
    match error {
        trail_backend_gix::Error::Lock(trail_lock::Error::Busy { path, .. }) => Some(format!(
            "Run the command again once the other one finishes. The lock file is {}.",
            path.display()
        )),
        _ => None,
    }
}

fn render(error: &trail_render::Error) -> Option<String> {
    match error {
        trail_render::Error::HandEdited { .. } => Some(
            "Trail can't import edits to task files yet. Undo your edit, or delete the file and Trail will write it again."
                .to_owned(),
        ),
        trail_render::Error::Record(trail_render_record::Error::NewerRecord { .. }) => {
            Some(UPDATE_TRAIL.to_owned())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, time::Duration};

    use trail_id::EntityId;
    use trail_keys::ResolveError;

    use super::hint;
    use crate::Error;

    fn board(error: trail_board::Error) -> Option<String> {
        hint(&Error::Board(error))
    }

    fn store(error: trail_store::Error) -> Option<String> {
        board(trail_board::Error::Store(error))
    }

    #[test]
    fn an_ambiguous_task_reference_lists_the_tasks_that_match() {
        let first: EntityId = "0".repeat(52).parse().unwrap();
        let second: EntityId = "g".repeat(52).parse().unwrap();

        let hint = board(trail_board::Error::Resolve(ResolveError::Ambiguous {
            reference: "APP-0".to_owned(),
            candidates: vec![first, second],
        }));

        assert_eq!(
            hint.unwrap(),
            format!("Use more characters of the ID. These tasks match:\n  {first}\n  {second}")
        );
    }

    #[test]
    fn a_lock_wait_that_gave_up_names_the_lock_file() {
        let busy = trail_lock::Error::Busy {
            path: PathBuf::from("/x/.git/trail/lock"),
            timeout: Duration::from_mins(10),
        };

        let hint = store(trail_store::Error::Backend(Box::new(
            trail_backend_gix::Error::Lock(busy),
        )));

        assert_eq!(
            hint.unwrap(),
            "Run the command again once the other one finishes. The lock file is /x/.git/trail/lock."
        );
    }

    #[test]
    fn a_task_with_newer_data_says_to_update_trail() {
        let hint = board(trail_board::Error::NewerData("APP-9dv4".to_owned()));

        assert_eq!(hint.unwrap(), "Update Trail to change this task.");
    }

    #[test]
    fn a_ref_that_moved_during_the_write_says_to_run_the_command_again() {
        let hint = store(trail_store::Error::RefMoved {
            name: trail_layout::StoreRef::Config,
            expected: None,
            actual: None,
        });

        assert_eq!(hint.unwrap(), "Run the command again.");
    }
}
