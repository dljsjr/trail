use std::time::{SystemTime, UNIX_EPOCH};

use trail_board::Error;
use trail_id::EntityId;
use trail_keys::ResolveError;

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
            Error::TrackedStore(trail_store::Error::TrackedStore("refs/trail-remotes/o".into())),
            "This repository already holds Trail data fetched from a remote (Git refs under refs/trail-remotes/). Trail cannot use it yet, so it did not set up new data here.".to_owned(),
        ),
        (
            Error::Log {
                entity: item,
                source: trail_log::Error::Empty,
            },
            format!("The history of the item {item} is not valid."),
        ),
        (
            Error::IdentityConfig("bad".into()),
            "Trail cannot get your identity.".to_owned(),
        ),
        (
            Error::MissingIdentity(item),
            format!(
                "The Git setting trail.identity names the identity {item}, but this repository has no such identity in its Trail data. Run `git config --unset trail.identity` to remove the setting."
            ),
        ),
        (
            Error::NewerData(item),
            format!(
                "Trail cannot change the item {item}. It has changes that this version of Trail does not understand. Update Trail."
            ),
        ),
        (
            Error::SaveIdentity("bad".into()),
            "Trail saved your identity in its data, but it did not save the Git setting trail.identity.".to_owned(),
        ),
        (
            Error::Time(clock),
            "Trail cannot read the system clock.".to_owned(),
        ),
        (
            Error::Encode(trail_op::Error::NotAnObject),
            "Trail cannot write the new change.".to_owned(),
        ),
        (
            Error::DuplicateProject(key),
            "A project with the key APP already exists. Use a different key.".to_owned(),
        ),
        (
            Error::ProjectNotFound("APP".parse().unwrap()),
            "There is no project with the key APP. Run `trail project list` to see the projects.".to_owned(),
        ),
        (
            Error::AmbiguousProject("APP".parse().unwrap()),
            "More than one project has the key APP.".to_owned(),
        ),
        (
            Error::ParentPlacement(item),
            format!("The parent task {item} has no known project."),
        ),
        (
            Error::IdentityNotFound(item),
            format!("There is no identity with the ID {item}."),
        ),
        (
            Error::EmptyUpdate,
            "There is no change to write. Give at least one field to change, such as --title or --status.".to_owned(),
        ),
        (
            Error::Render("bad".into()),
            "Trail saved the change, but it could not update the task files.".to_owned(),
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn an_error_from_a_lower_layer_that_says_it_all_is_shown_as_it_is() {
    assert_eq!(
        Error::from(ResolveError::NotFound("APP-zzzz".to_owned())).to_string(),
        "No task matches \"APP-zzzz\". Run `trail task list` to see the tasks."
    );
    assert_eq!(
        Error::from(trail_task::Error::ParentProject).to_string(),
        "A subtask must be in the same project as its parent."
    );
    assert_eq!(
        Error::CheckRender("The task file x was changed by hand.".into()).to_string(),
        "The task file x was changed by hand."
    );
    assert_eq!(
        Error::from(trail_store::Error::EmptyAppend).to_string(),
        "An append needs at least one change."
    );
}
