//! The advice that follows a report: a hint, or the fact that the error is a
//! bug in Trail. The crate that raises a failure classifies it. A hint that
//! names a command, a setting, or a path lives here, so that no lower crate
//! names a command.

use std::{error::Error as StdError, path::Path};

use trail_commands::{FileRefusal, ImportError};
use trail_git_config::PruneExpireWarning;
use trail_identity::UserSetting;
use trail_identity_labels::LookupRefusal;
use trail_keys::ResolveError;
use trail_md_edit::EditRefusal;
use trail_recovery::{Recover, Recovery};

use crate::Error;

const UPDATE_TRAIL: &str = "Update Trail.";

#[derive(Debug, PartialEq, Eq)]
pub enum Advice {
    Hint(String),
    /// Only a bug in Trail causes this error.
    Bug,
}

fn hint(text: impl Into<String>) -> Option<Advice> {
    Some(Advice::Hint(text.into()))
}

/// The advice for a failure.
pub(crate) fn report_advice(error: &Error) -> (Option<Advice>, Option<String>) {
    match error {
        Error::Markdown(crate::md::Error::Draft(draft)) => draft.advice(),
        _ => (advice(error), None),
    }
}

fn advice(error: &Error) -> Option<Advice> {
    recovery(error.recovery()).or_else(|| suggestion(error))
}

pub(crate) fn command_advice(error: &trail_commands::Error) -> Option<Advice> {
    recovery(error.recovery()).or_else(|| session(error))
}

fn recovery(recovery: Option<Recovery>) -> Option<Advice> {
    match recovery {
        Some(Recovery::UpdateTrail) => hint(UPDATE_TRAIL),
        Some(Recovery::Bug) => Some(Advice::Bug),
        None => None,
    }
}

pub(crate) fn retained_draft(path: &Path) -> String {
    format!("Find the draft at {}.", path.display())
}

fn draft_advice(reason: &FileRefusal) -> Option<String> {
    match reason {
        FileRefusal::Edit(EditRefusal::Identity(error)) => identity_candidates(error),
        FileRefusal::Format(trail_task_md::Error::NoValue { list: true, .. }) => {
            Some("To remove these relations, delete the line or write `[]`.".to_owned())
        }
        FileRefusal::Format(trail_task_md::Error::NoValue { list: false, .. }) => Some(
            "If you meant that text, quote it, such as `\"~\"`. To remove a field that can be left out, delete its line."
                .to_owned(),
        ),
        _ => None,
    }
}

/// The advice for a warning.
pub fn warning_advice(warning: &(dyn StdError + 'static)) -> Option<Advice> {
    if warning.is::<trail_commands::DivergenceWarning>() {
        return hint("Run `trail task list` to see them.".to_owned());
    }
    warning
        .downcast_ref::<PruneExpireWarning>()
        .and_then(|warning| hint(prune_expire(warning)))
}

fn suggestion(error: &Error) -> Option<Advice> {
    match error {
        Error::LegacySource(trail_legacy::Error::Git(error)) => backend(error),
        Error::LegacySource(trail_legacy::Error::Repository(error)) | Error::Repository(error) => {
            repository(error)
        }
        Error::Skill(crate::skill::Error::Modified(_)) => {
            hint("To replace this copy, run the install command with `--force`.")
        }
        Error::Format(_) | Error::Output(_) | Error::LegacySource(_) | Error::Skill(_) => None,
        Error::Git(error) => session_git(error),
        Error::Session(error) => session(error),
        Error::Markdown(crate::md::Error::SelectEditor(
            trail_editor::SelectError::NotConfigured,
        )) => hint("Pass `--editor` or set `VISUAL` or `EDITOR`."),
        Error::Markdown(_) => None,
    }
}

fn repository(error: &trail_repository::Error) -> Option<Advice> {
    match error {
        trail_repository::Error::Reftable(_) => {
            hint("Convert it with `git refs migrate --ref-format=files`.")
        }
        trail_repository::Error::ObjectFormat { .. } => {
            hint("Create the repository with `git init --object-format=sha1`.")
        }
        trail_repository::Error::Untrusted { path, .. } => hint(format!(
            "If you trust it, run `git config --global --add safe.directory {}`.",
            path.display()
        )),
        _ => None,
    }
}

fn session_git(error: &trail_commands_git::Error) -> Option<Advice> {
    match error {
        trail_commands_git::Error::GitConfig(error) => git_config(error),
        trail_commands_git::Error::PushRejected {
            remote,
            kind,
            destination,
            ..
        } => push_rejected(remote, kind, destination.as_deref()),
        trail_commands_git::Error::Transport(_) => None,
        trail_commands_git::Error::Backend(error) => backend(error),
        trail_commands_git::Error::Store(error) => store(error),
        trail_commands_git::Error::Session(error) => session(error),
    }
}

fn push_rejected(
    remote: &trail_layout::RemoteName,
    kind: &trail_transport::Rejection,
    destination: Option<&str>,
) -> Option<Advice> {
    use trail_transport::Rejection;

    match (kind, destination) {
        (Rejection::RemoteMoved, Some(_)) => hint(
            "Trail fetches only from the remote's fetch URL. Bring the repository at that push URL up to date outside Trail, then retry `trail sync --push`.",
        ),
        (Rejection::RemoteMoved, None) => hint(format!(
            "Git remote `{remote}` changed. Run `trail sync {remote} --push` to bring in its changes and share yours."
        )),
        (Rejection::Other, _) => None,
    }
}

fn session(error: &trail_commands::Error) -> Option<Advice> {
    match error {
        trail_commands::Error::Store(error) => store(error),
        trail_commands::Error::Import(ImportError::Nonempty) => {
            hint("Choose a destination that has no Trail data besides its initialization.")
        }
        trail_commands::Error::ProjectNotFound(_) => {
            hint("Run `trail project list` to see the projects.")
        }
        trail_commands::Error::ProjectIdNotFound(_) => {
            hint("Run `trail -f json project list` to see project IDs.")
        }
        trail_commands::Error::AmbiguousProjectUpdate { candidates, .. } => {
            let lines: String = candidates.iter().map(|id| format!("\n  {id}")).collect();
            hint(format!("Use one of these project IDs:{lines}"))
        }
        trail_commands::Error::EmptyUpdate => {
            hint("Give at least one field to change, such as `--status` or `--title`.")
        }
        trail_commands::Error::Resolve(ResolveError::NotFound(_)) => {
            hint("Run `trail task list` to see the tasks.")
        }
        trail_commands::Error::Resolve(ResolveError::Ambiguous { candidates, .. }) => {
            let lines: String = candidates.iter().map(|id| format!("\n  {id}")).collect();
            hint(format!(
                "Use more characters of the ID. These tasks match:{lines}"
            ))
        }
        trail_commands::Error::IdentityLookup(error) => {
            identity_candidates(error).map(Advice::Hint)
        }
        trail_commands::Error::IdentityConfig(error) => identity_config(error.as_ref()),
        trail_commands::Error::MissingIdentity(_) | trail_commands::Error::ReservedAuthor => hint(
            "Run `git config --unset trail.identity`, and Trail will create a new identity on your next change.",
        ),
        trail_commands::Error::SaveIdentity(_) => {
            hint("Resolve the Git configuration problem before making another change.")
        }
        trail_commands::Error::Task(error) => task(error),
        trail_commands::Error::Rule(error) => hint(error.repair()),
        trail_commands::Error::DraftRefused(reason) => draft_advice(reason).map(Advice::Hint),
        _ => None,
    }
}

fn identity_candidates(error: &LookupRefusal) -> Option<String> {
    let LookupRefusal::Ambiguous { candidates, .. } = error else {
        return None;
    };
    let lines: String = candidates
        .iter()
        .map(|candidate| format!("\n  {}", candidate.label))
        .collect();
    Some(format!("Use one of these identity labels:{lines}"))
}

fn store(error: &trail_store::Error) -> Option<Advice> {
    match error {
        trail_store::Error::MissingConfig | trail_store::Error::NoSyncStore(_) => {
            hint("Run `trail init` to set it up.")
        }
        trail_store::Error::TrackedStore { first, rest } => match rest.as_slice() {
            [] => hint(format!("Run `trail sync {first}` to join it.")),
            _ => hint("Run `trail sync <remote>` with the remote to join."),
        },
        trail_store::Error::TrackingRefName(name) => hint(format!(
            "Delete it with `git update-ref -d {}`.",
            name.escape_debug()
        )),
        trail_store::Error::ConfigMismatch { remote, .. } => hint(format!(
            "Check that `{remote}` is the Git remote you want to sync with."
        )),
        trail_store::Error::RefMoved { .. } => hint("Run the command again."),
        trail_store::Error::Backend(error) => backend(error),
        trail_store::Error::Guard(error) => gc_guard(error),
        _ => None,
    }
}

fn gc_guard(error: &trail_gc_guard::Error) -> Option<Advice> {
    match error {
        trail_gc_guard::Error::StillRunning { path, .. } => hint(format!(
            "Your change may have been saved. Once `git gc` finishes, check whether it's there with `trail task show` or `trail project show` before you run the command again. The `git gc` process file is {}.",
            path.display()
        )),
        trail_gc_guard::Error::Lost => hint("Run the command again."),
        trail_gc_guard::Error::Backend(error) => backend(error),
        trail_gc_guard::Error::GcPid { .. } => None,
    }
}

fn git_config(error: &trail_git_config::Error) -> Option<Advice> {
    match error {
        trail_git_config::Error::ReplacedRemote(remote) => hint(format!(
            "Remove it, then run `git config trail.fetch {remote}` and `git config trail.push {remote}`."
        )),
        trail_git_config::Error::Identity(_) => {
            hint("Fix the value, or run `git config --unset trail.identity` to get a new identity.")
        }
        _ => None,
    }
}

/// The advice for a failure to read or save the identity in Git settings.
fn identity_config(error: &(dyn StdError + 'static)) -> Option<Advice> {
    error
        .downcast_ref::<trail_identity::Error>()
        .and_then(identity)
        .or_else(|| {
            error
                .downcast_ref::<trail_git_config::Error>()
                .and_then(git_config)
        })
}

fn identity(error: &trail_identity::Error) -> Option<Advice> {
    match error {
        trail_identity::Error::GitUser(setting) => {
            let example = match setting {
                UserSetting::Name => "\"Your Name\"",
                UserSetting::Email => "\"you@example.com\"",
            };
            hint(format!(
                "Trail uses your Git name and email as your identity. Run `git config --global {setting} {example}`."
            ))
        }
        trail_identity::Error::UserLine(_) => None,
    }
}

fn prune_expire(warning: &PruneExpireWarning) -> &'static str {
    match warning {
        PruneExpireWarning::UnderOneHour(_) => "Set it to `never` or to at least 1 hour.",
        PruneExpireWarning::Unreadable(_) => {
            "Set it to `never` or to at least 1 hour, so `git gc` keeps new Trail data."
        }
    }
}

fn task(error: &trail_task::Error) -> Option<Advice> {
    let text = match error {
        trail_task::Error::ParentRequired => "Add `--parent <task>`.",
        trail_task::Error::ParentForbidden => "Leave out `--kind`, or use `--kind SUBTASK`.",
        trail_task::Error::ResolutionRequired => {
            "Use `trail task complete <task> --resolution DONE` instead."
        }
        _ => return None,
    };
    hint(text)
}

fn backend(error: &trail_backend_gix::Error) -> Option<Advice> {
    match error {
        trail_backend_gix::Error::Lock(trail_lock::Error::Busy { path, .. }) => hint(format!(
            "Run the command again once the other one finishes. The lock file is {}.",
            path.display()
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, time::Duration};

    use trail_id::EntityId;
    use trail_keys::ResolveError;

    use super::{Advice, advice};
    use crate::Error;

    fn session(error: trail_commands::Error) -> Option<Advice> {
        advice(&Error::Session(error))
    }

    fn hint(text: impl Into<String>) -> Option<Advice> {
        Some(Advice::Hint(text.into()))
    }

    fn store(error: trail_store::Error) -> Option<Advice> {
        session(trail_commands::Error::Store(error))
    }

    #[test]
    fn an_ambiguous_task_reference_lists_the_tasks_that_match() {
        let first: EntityId = "0".repeat(52).parse().unwrap();
        let second: EntityId = "g".repeat(52).parse().unwrap();

        let given = session(trail_commands::Error::Resolve(ResolveError::Ambiguous {
            reference: "APP-0".to_owned(),
            candidates: vec![first, second],
        }));

        assert_eq!(
            given,
            hint(format!(
                "Use more characters of the ID. These tasks match:\n  {first}\n  {second}"
            ))
        );
    }

    #[test]
    fn a_repository_that_another_user_owns_says_how_to_trust_it() {
        let given = advice(&Error::Repository(trail_repository::Error::Untrusted {
            path: PathBuf::from("/srv/shared"),
            source: "bad".into(),
        }));

        assert_eq!(
            given,
            hint("If you trust it, run `git config --global --add safe.directory /srv/shared`.")
        );
    }

    #[test]
    fn a_lock_wait_that_gave_up_names_the_lock_file() {
        let busy = trail_lock::Error::Busy {
            path: PathBuf::from("/x/.git/trail/lock"),
            timeout: Duration::from_mins(10),
        };

        let given = store(trail_store::Error::Backend(trail_backend_gix::Error::Lock(
            busy,
        )));

        assert_eq!(
            given,
            hint(
                "Run the command again once the other one finishes. The lock file is /x/.git/trail/lock."
            )
        );
    }

    #[test]
    fn a_missing_git_email_shows_the_command_that_sets_it() {
        let given = session(trail_commands::Error::IdentityConfig(Box::new(
            trail_identity::Error::GitUser(trail_identity::UserSetting::Email),
        )));

        assert_eq!(
            given,
            hint(
                "Trail uses your Git name and email as your identity. Run `git config --global user.email \"you@example.com\"`."
            )
        );
    }

    #[test]
    fn an_identity_setting_that_names_no_identity_says_how_to_start_over() {
        let given = session(trail_commands::Error::MissingIdentity(
            "0".repeat(52).parse().unwrap(),
        ));

        assert_eq!(
            given,
            hint(
                "Run `git config --unset trail.identity`, and Trail will create a new identity on your next change."
            )
        );
    }

    #[test]
    fn an_identity_save_failure_advises_fixing_the_configuration() {
        let given = session(trail_commands::Error::SaveIdentity("bad".into()));

        assert_eq!(
            given,
            hint("Resolve the Git configuration problem before making another change.")
        );
    }

    #[test]
    fn a_bug_found_while_changes_are_combined_is_a_bug() {
        let entity = "0".repeat(52).parse().unwrap();

        let given = store(trail_store::Error::MergeObserver {
            entity,
            source: trail_store::Error::EmptyAppend.into(),
        });

        assert_eq!(given, Some(Advice::Bug));
    }

    #[test]
    fn data_from_a_newer_trail_says_to_update_trail() {
        assert_eq!(
            store(trail_store::Error::NewerConfig(2)),
            hint("Update Trail.")
        );
    }

    #[test]
    fn a_gc_wait_that_gave_up_says_that_the_change_may_be_saved() {
        let given = store(trail_store::Error::Guard(
            trail_gc_guard::Error::StillRunning {
                path: PathBuf::from("/x/.git/gc.pid"),
                source: trail_gc_guard::StillRunning("process 1 on host".to_owned()),
            },
        ));

        assert_eq!(
            given,
            hint(
                "Your change may have been saved. Once `git gc` finishes, check whether it's there with `trail task show` or `trail project show` before you run the command again. The `git gc` process file is /x/.git/gc.pid."
            )
        );
    }

    #[test]
    fn a_lost_write_says_to_run_the_command_again() {
        let given = store(trail_store::Error::Guard(trail_gc_guard::Error::Lost {}));

        assert_eq!(given, hint("Run the command again."));
    }

    #[test]
    fn a_ref_that_moved_during_the_write_says_to_run_the_command_again() {
        let given = store(trail_store::Error::RefMoved {
            expected: None,
            actual: None,
        });

        assert_eq!(given, hint("Run the command again."));
    }
}
