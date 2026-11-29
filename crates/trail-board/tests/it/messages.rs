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
            Error::TrackedStore(trail_store::Error::TrackedStore(
                "refs/trail-remotes/o".into(),
            )),
            "This repository has Trail data from a remote. Trail cannot use it yet.".to_owned(),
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
            "Cannot get your identity.".to_owned(),
        ),
        (
            Error::MissingIdentity(item),
            format!(
                "Git setting trail.identity names {item}, which is not in this repository. Run `git config --unset trail.identity`."
            ),
        ),
        (
            Error::NewerData(item),
            format!(
                "Cannot change the item {item}: it has changes from a newer Trail. Update Trail."
            ),
        ),
        (
            Error::SaveIdentity("bad".into()),
            "Saved your identity, but cannot set the Git setting trail.identity.".to_owned(),
        ),
        (
            Error::Time(clock),
            "Cannot read the system clock.".to_owned(),
        ),
        (
            Error::DuplicateProject(key),
            "The project APP already exists.".to_owned(),
        ),
        (
            Error::ProjectNotFound("APP".parse().unwrap()),
            "No project has the key APP. Run `trail project list` to see the projects.".to_owned(),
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
            format!("No identity has the ID {item}."),
        ),
        (
            Error::EmptyUpdate,
            "No field to change. Use an option such as --title or --status.".to_owned(),
        ),
        (
            Error::Render("bad".into()),
            "Saved the change, but cannot update the task files.".to_owned(),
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
        "A subtask must be in the same project as its parent."
    );
    assert_eq!(
        Error::from(trail_store::Error::EmptyAppend).to_string(),
        "An append needs at least one change."
    );
    assert_eq!(
        Error::from(trail_op::Error::NotAnObject).to_string(),
        "The change record is not a JSON object."
    );
}

#[test]
fn a_task_that_cannot_be_found_and_a_command_that_cannot_run_name_what_failed() {
    let not_found = Error::from(ResolveError::NotFound("APP-zzzz".to_owned()));
    let hand_edited = Error::CheckRender("x was changed by hand.".into());

    assert_eq!(not_found.to_string(), "Cannot find the task.");
    assert_eq!(
        std::error::Error::source(&not_found).unwrap().to_string(),
        "No task matches \"APP-zzzz\". Run `trail task list` to see the tasks."
    );
    assert_eq!(hand_edited.to_string(), "Cannot run the command.");
    assert_eq!(
        std::error::Error::source(&hand_edited).unwrap().to_string(),
        "x was changed by hand."
    );
}
