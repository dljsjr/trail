//! The hint that follows a line of a report. Hints live here, not in the
//! crates that raise the errors, so that no lower crate names a command.

use std::error::Error as StdError;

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
        trail_board_git::Error::GitConfig(_) | trail_board_git::Error::Backend(_) => None,
        trail_board_git::Error::Store(error) => store(error),
        trail_board_git::Error::Board(error) => board(error),
    }
}

fn board(error: &trail_board::Error) -> Option<String> {
    match error {
        trail_board::Error::Store(error) => store(error),
        _ => None,
    }
}

fn store(error: &trail_store::Error) -> Option<String> {
    match error {
        trail_store::Error::MissingConfig => Some("Run `trail init` to set it up.".to_owned()),
        trail_store::Error::NewerConfig(_) => Some(UPDATE_TRAIL.to_owned()),
        _ => None,
    }
}

fn render(error: &trail_render::Error) -> Option<String> {
    match error {
        trail_render::Error::Record(trail_render_record::Error::NewerRecord { .. }) => {
            Some(UPDATE_TRAIL.to_owned())
        }
        _ => None,
    }
}
