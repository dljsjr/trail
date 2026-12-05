use std::time::{SystemTime, UNIX_EPOCH};

use trail_commands::Error;
use trail_id::EntityId;
use trail_keys::ResolveError;
use trail_recovery::{Recover, Recovery};

use crate::Failure;

fn id(digit: char) -> EntityId {
    digit.to_string().repeat(52).parse().unwrap()
}

#[test]
fn each_error_says_what_is_wrong_and_what_to_do() {
    let key = "APP".parse().unwrap();
    let item = id('0');
    let clock = UNIX_EPOCH.duration_since(SystemTime::now()).unwrap_err();
    let cases = [
        (
            Error::from(trail_entity::Error::Log {
                entity: item,
                source: trail_log::Error::Empty.into(),
            }),
            format!("Trail data is damaged: the history of item {item} isn't valid"),
        ),
        (
            Error::IdentityConfig("Git setting `user.name` isn't set".into()),
            "Git setting `user.name` isn't set".to_owned(),
        ),
        (
            Error::MissingIdentity(item),
            format!(
                "Git setting `trail.identity` names an identity that isn't in this repository: {item}"
            ),
        ),
        (
            Error::SaveIdentity("bad".into()),
            "Saved your change, but couldn't save the Git setting `trail.identity`".to_owned(),
        ),
        (
            Error::Time(clock),
            "Couldn't read the system clock".to_owned(),
        ),
        (
            Error::DuplicateProject(key),
            "Project `APP` already exists".to_owned(),
        ),
        (
            Error::ProjectNotFound("APP".parse().unwrap()),
            "No project has the key `APP`".to_owned(),
        ),
        (
            Error::AmbiguousProject("APP".parse().unwrap()),
            "More than one project has the key `APP`".to_owned(),
        ),
        (
            Error::Unlisted(item),
            format!("Couldn't find item {item}, which this command had found"),
        ),
        (
            Error::IdentityNotFound(item),
            format!("No identity has the ID {item}"),
        ),
        (Error::EmptyUpdate, "Nothing to update".to_owned()),
        (
            Error::WriteTaskFiles(Failure("bad".into()).into()),
            "Saved your change, but couldn't update the task files".to_owned(),
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn an_error_from_a_lower_layer_that_says_it_all_is_shown_as_it_is() {
    assert_eq!(
        Error::from(trail_task::Error::ParentProject).to_string(),
        "A subtask must be in the same project as its parent"
    );
    assert_eq!(
        Error::from(trail_store::Error::EmptyAppend).to_string(),
        "An append needs at least one change"
    );
    assert_eq!(
        Error::from(trail_op::Error::NotAnObject).to_string(),
        "The change record isn't a JSON object"
    );
}

#[test]
fn a_task_that_cannot_be_found_and_a_command_that_cannot_run_show_only_the_reason() {
    let not_found = Error::from(ResolveError::NotFound("APP-zzzz".to_owned()));
    let hand_edited =
        Error::CheckTaskFiles(Failure("A task file was edited by hand: x".into()).into());

    assert_eq!(not_found.to_string(), "No task matches `APP-zzzz`");
    assert!(std::error::Error::source(&not_found).is_none());
    assert_eq!(hand_edited.to_string(), "A task file was edited by hand: x");
    assert!(std::error::Error::source(&hand_edited).is_none());
}

#[test]
fn a_command_failure_has_the_class_of_the_cause_below_it() {
    let newer = || trail_store::Error::NewerConfig(2);
    let wrappers = [
        Error::Store(newer()),
        Error::CheckTaskFiles(newer().into()),
        Error::WriteTaskFiles(newer().into()),
    ];
    for error in wrappers {
        assert_eq!(error.recovery(), Some(Recovery::UpdateTrail), "{error}");
    }
    let bugs = [
        Error::Unlisted(id('0')),
        Error::from(trail_entity::Error::Unreadable {
            entity: id('0'),
            value: trail_entity::Unreadable::Times,
        }),
        Error::from(trail_task::Error::UnreadableChange(
            "status".parse().unwrap(),
        )),
    ];
    for error in bugs {
        assert_eq!(error.recovery(), Some(Recovery::Bug), "{error}");
    }
    assert_eq!(Error::EmptyUpdate.recovery(), None);
}

/// The command line chooses its advice by these variants.
#[test]
fn a_failure_to_read_the_state_is_the_command_s_own_failure_of_its_kind() {
    let store = Error::from(trail_views::Error::Store(trail_store::Error::NewerConfig(
        2,
    )));
    let entity = Error::from(trail_views::Error::Entity(
        trail_entity::Error::Unreadable {
            entity: id('0'),
            value: trail_entity::Unreadable::Times,
        },
    ));
    let unnamed = Error::from(trail_views::Error::Unnamed(id('0')));

    assert!(matches!(store, Error::Store(_)), "{store}");
    assert!(matches!(entity, Error::Entity(_)), "{entity}");
    assert_eq!(
        unnamed.to_string(),
        format!("Couldn't give task {} a key", id('0'))
    );
    assert_eq!(unnamed.recovery(), Some(Recovery::Bug));
}
