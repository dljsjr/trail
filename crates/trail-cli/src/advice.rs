//! The advice that follows a line of a report: a hint, or the fact that the
//! error is a bug in Trail. Advice lives here, not in the crates that raise
//! the errors, so that no lower crate names a command.

use std::error::Error as StdError;

use trail_git_config::PruneExpireWarning;
use trail_held_reason::RefusalKind;
use trail_identity::UserSetting;
use trail_keys::ResolveError;
use trail_opindex::NotIntroduced;
use trail_repo_check::Refusal;

use crate::Error;

const UPDATE_TRAIL: &str = "Update Trail.";
const FIX_TASK_FILE: &str = "Fix the task file, or delete it and Trail will write it again.";

pub(crate) fn held_hint(reason: &trail_commands::FileRefusal) -> &'static str {
    if reason.kind() == RefusalKind::NewerTarget {
        UPDATE_TRAIL
    } else {
        FIX_TASK_FILE
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Advice {
    Hint(String),
    /// Only a bug in Trail causes this error.
    Bug,
}

fn hint(text: impl Into<String>) -> Option<Advice> {
    Some(Advice::Hint(text.into()))
}

/// The advice for one link of an error chain, if it has any. A transparent
/// variant shows its inner error's message, so its advice is the inner one's.
pub fn advice(error: &(dyn StdError + 'static)) -> Option<Advice> {
    if let Some(error) = error.downcast_ref::<Error>() {
        return cli(error);
    }
    if let Some(error) = error.downcast_ref::<trail_files::Error>() {
        return task_files(error);
    }
    if let Some(error) = error.downcast_ref::<trail_backend_gix::Error>() {
        return backend(error);
    }
    if let Some(error) = error.downcast_ref::<trail_git_config::Error>() {
        return git_config(error);
    }
    if let Some(error) = error.downcast_ref::<trail_conflict_detect::Error>() {
        return match error {
            trail_conflict_detect::Error::NewerData { .. } => hint(UPDATE_TRAIL),
            trail_conflict_detect::Error::NoBase { .. }
            | trail_conflict_detect::Error::Causality(_) => Some(Advice::Bug),
            trail_conflict_detect::Error::Encode(_) => None,
        };
    }
    if let Some(error) = error.downcast_ref::<trail_identity::Error>() {
        return identity(error);
    }
    if error.is::<NotIntroduced>() {
        return Some(Advice::Bug);
    }
    if let Some(warning) = error.downcast_ref::<PruneExpireWarning>() {
        return hint(prune_expire(warning));
    }
    None
}

fn cli(error: &Error) -> Option<Advice> {
    match error {
        Error::Discover(_) | Error::Output(_) => None,
        Error::Refusal(refusal) => match refusal {
            Refusal::Reftable(_) => hint("Convert it with `git refs migrate --ref-format=files`."),
            Refusal::ObjectFormat { .. } => {
                hint("Create the repository with `git init --object-format=sha1`.")
            }
            Refusal::Config { .. } => None,
        },
        Error::Git(error) => session_git(error),
        Error::Session(error) => session(error),
    }
}

fn session_git(error: &trail_commands_git::Error) -> Option<Advice> {
    match error {
        trail_commands_git::Error::GitConfig(error) => git_config(error),
        trail_commands_git::Error::Transport(trail_transport::Error::PushPermitMismatch {
            ..
        }) => Some(Advice::Bug),
        trail_commands_git::Error::PushRejected { remote, report } => push_rejected(remote, report),
        trail_commands_git::Error::Transport(_) | trail_commands_git::Error::RemoteName(_) => None,
        trail_commands_git::Error::Backend(error) => backend(error),
        trail_commands_git::Error::Store(error) => store(error),
        trail_commands_git::Error::Session(error) => session(error),
    }
}

fn push_rejected(
    remote: &trail_layout::RemoteName,
    report: &trail_transport::PushReport,
) -> Option<Advice> {
    use trail_transport::{PushRef, Rejection};

    let moved = report.refs.iter().any(|status| {
        matches!(
            status,
            PushRef::Refused {
                kind: Rejection::RemoteMoved,
                ..
            }
        )
    });
    if moved {
        hint(format!(
            "Git remote `{remote}` changed. Run `trail sync {remote}` again to bring in its changes."
        ))
    } else {
        None
    }
}

fn session(error: &trail_commands::Error) -> Option<Advice> {
    match error {
        trail_commands::Error::Store(error) => store(error),
        trail_commands::Error::ProjectNotFound(_) => {
            hint("Run `trail project list` to see the projects.")
        }
        trail_commands::Error::EmptyUpdate => {
            hint("Give at least one field to change, such as `--status` or `--title`.")
        }
        trail_commands::Error::NewerData(_) => hint("Update Trail to change this task."),
        trail_commands::Error::HeldEdit { source, .. } => hint(held_hint(source)),
        trail_commands::Error::Resolve(ResolveError::NotFound(_)) => {
            hint("Run `trail task list` to see the tasks.")
        }
        trail_commands::Error::Resolve(ResolveError::Ambiguous { candidates, .. }) => {
            let lines: String = candidates.iter().map(|id| format!("\n  {id}")).collect();
            hint(format!(
                "Use more characters of the ID. These tasks match:{lines}"
            ))
        }
        trail_commands::Error::CheckTaskFiles(error)
        | trail_commands::Error::IdentityConfig(error) => advice(error.as_ref()),
        trail_commands::Error::MissingIdentity(_) => hint(
            "Run `git config --unset trail.identity`, and Trail will create a new identity on your next change.",
        ),
        trail_commands::Error::SaveIdentity(_) => {
            hint("Your change wasn't made. Run the command again once this is fixed.")
        }
        trail_commands::Error::Task(error) => task(error),
        _ => None,
    }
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
        trail_store::Error::NewerConfig(_) => hint(UPDATE_TRAIL),
        trail_store::Error::ConfigMismatch { remote, .. } => hint(format!(
            "Check that `{remote}` is the Git remote you want to sync with."
        )),
        trail_store::Error::RefMoved { .. } => hint("Run the command again."),
        trail_store::Error::Backend(error) => advice(error.as_ref()),
        trail_store::Error::MergeObserver { source, .. } => {
            source.downcast_ref::<trail_store::Error>().and_then(store)
        }
        trail_store::Error::Prolly(trail_prolly::Error::EmptyAppend)
        | trail_store::Error::EmptyTransaction
        | trail_store::Error::EmptyAppend
        | trail_store::Error::WrongType { .. }
        | trail_store::Error::MissingEntity(_)
        | trail_store::Error::EntityExists(_)
        | trail_store::Error::CreateOnExistingItem(_)
        | trail_store::Error::ChangeWithoutItem(_)
        | trail_store::Error::MergeAppend => Some(Advice::Bug),
        trail_store::Error::Prolly(_)
        | trail_store::Error::AlreadyInitialized
        | trail_store::Error::OrphanedRefs { .. }
        | trail_store::Error::ConfigParents(_)
        | trail_store::Error::ConfigTree { .. }
        | trail_store::Error::ConfigBytes { .. }
        | trail_store::Error::Layout { .. }
        | trail_store::Error::EmptyTree(_)
        | trail_store::Error::TreeOrder(_)
        | trail_store::Error::TreeMode { .. }
        | trail_store::Error::ChunkName { .. }
        | trail_store::Error::WrongRecord(_)
        | trail_store::Error::InvalidLog { .. }
        | trail_store::Error::MergeAuthor(_)
        | trail_store::Error::Encode(_)
        | trail_store::Error::MixedNode(_) => None,
        trail_store::Error::Guard(error) => gc_guard(error),
    }
}

fn gc_guard(error: &trail_gc_guard::Error) -> Option<Advice> {
    match error {
        trail_gc_guard::Error::StillRunning { path, .. } => hint(format!(
            "Your change may have been saved. Once `git gc` finishes, check whether it's there with `trail task show` or `trail project show` before you run the command again. The `git gc` process file is {}.",
            path.display()
        )),
        trail_gc_guard::Error::Lost { .. } => hint("Run the command again."),
        trail_gc_guard::Error::Backend(error) => advice(error.as_ref()),
        trail_gc_guard::Error::GcPid { .. } => None,
    }
}

fn git_config(error: &trail_git_config::Error) -> Option<Advice> {
    match error {
        trail_git_config::Error::Identity(_) => {
            hint("Fix the value, or run `git config --unset trail.identity` to get a new identity.")
        }
        _ => None,
    }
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
        trail_backend_gix::Error::Mode(_) => Some(Advice::Bug),
        _ => None,
    }
}

fn task_files(error: &trail_files::Error) -> Option<Advice> {
    match error {
        trail_files::Error::Manifest(trail_file_manifest::Error::NewerManifest { .. }) => {
            hint(UPDATE_TRAIL)
        }
        trail_files::Error::Manifest(trail_file_manifest::Error::InvalidManifest { .. }) => hint(
            "Copy any edits you made to task files somewhere safe, then delete it. Trail will write a new record and fresh task files.",
        ),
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
    fn a_lock_wait_that_gave_up_names_the_lock_file() {
        let busy = trail_lock::Error::Busy {
            path: PathBuf::from("/x/.git/trail/lock"),
            timeout: Duration::from_mins(10),
        };

        let given = store(trail_store::Error::Backend(Box::new(
            trail_backend_gix::Error::Lock(busy),
        )));

        assert_eq!(
            given,
            hint(
                "Run the command again once the other one finishes. The lock file is /x/.git/trail/lock."
            )
        );
    }

    #[test]
    fn a_task_with_newer_data_says_to_update_trail() {
        let given = session(trail_commands::Error::NewerData("APP-9dv4".to_owned()));

        assert_eq!(given, hint("Update Trail to change this task."));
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
    fn an_identity_that_could_not_be_saved_says_the_change_was_not_made() {
        let given = session(trail_commands::Error::SaveIdentity("bad".into()));

        assert_eq!(
            given,
            hint("Your change wasn't made. Run the command again once this is fixed.")
        );
    }

    #[test]
    fn a_merge_that_asks_about_a_change_of_neither_history_is_a_bug() {
        let operation = "0".repeat(52).parse().unwrap();

        let given = advice(&trail_opindex::NotIntroduced(operation));

        assert_eq!(given, Some(Advice::Bug));
    }

    #[test]
    fn errors_that_only_a_bug_can_cause_are_bugs() {
        use trail_op::{EntityType, OpKind};

        let entity: EntityId = "0".repeat(52).parse().unwrap();
        let bugs = [
            trail_store::Error::EmptyTransaction,
            trail_store::Error::EmptyAppend,
            trail_store::Error::WrongType {
                expected: EntityType::Task,
                actual: EntityType::Project,
            },
            trail_store::Error::MissingEntity(entity),
            trail_store::Error::EntityExists(entity),
            trail_store::Error::CreateOnExistingItem(entity),
            trail_store::Error::ChangeWithoutItem(OpKind::SetBody),
            trail_store::Error::MergeAppend,
            trail_store::Error::Prolly(trail_prolly::Error::EmptyAppend),
            trail_store::Error::Backend(Box::new(trail_backend_gix::Error::Mode(0o100755))),
        ];
        for error in bugs {
            let message = error.to_string();
            assert_eq!(store(error), Some(Advice::Bug), "{message}");
        }
        let damaged = trail_store::Error::WrongRecord("0".repeat(52).parse().unwrap());
        assert!(store(damaged).is_none());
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
        let given = store(trail_store::Error::Guard(trail_gc_guard::Error::Lost {
            name: trail_layout::StoreRef::Config,
        }));

        assert_eq!(given, hint("Run the command again."));
    }

    #[test]
    fn a_ref_that_moved_during_the_write_says_to_run_the_command_again() {
        let given = store(trail_store::Error::RefMoved {
            name: trail_layout::StoreRef::Config,
            expected: None,
            actual: None,
        });

        assert_eq!(given, hint("Run the command again."));
    }
}
