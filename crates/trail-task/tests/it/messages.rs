use std::error::Error as _;

use trail_one_line::Title;
use trail_recovery::{Recover, Recovery};
use trail_task::{Body, Error};

#[test]
fn every_error_says_what_to_change() {
    let cases = [
        (
            Error::Body,
            "can't contain carriage returns (\\r); use \\n line breaks",
        ),
        (Error::ParentRequired, "A subtask needs a parent"),
        (Error::ParentForbidden, "Only a subtask can have a parent"),
        (
            Error::ParentProject,
            "A subtask must be in the same project as its parent",
        ),
        (
            Error::ParentKind,
            "A subtask's parent must be a task or a bug, not another subtask",
        ),
        (
            Error::ResolutionRequired,
            "A completed task needs a resolution",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn an_empty_title_and_a_description_with_a_carriage_return_are_refused_with_those_messages() {
    assert_eq!(
        "".parse::<Title>().unwrap_err().to_string(),
        "can't be empty"
    );
    assert_eq!(
        "a\r\nb".parse::<Body>().unwrap_err().to_string(),
        "can't contain carriage returns (\\r); use \\n line breaks"
    );
}

#[test]
fn a_title_with_a_line_break_shows_the_rule_as_its_own_message() {
    let error = "two\nlines".parse::<Title>().unwrap_err();

    assert_eq!(error.to_string(), "must be a single line");
    assert!(error.source().is_none());
}

#[test]
fn only_a_value_that_trail_made_and_cant_read_is_a_bug() {
    let unreadable = Error::UnreadableChange("status".parse().unwrap());

    assert_eq!(
        unreadable.to_string(),
        "Couldn't read the new value of field `status`"
    );
    assert_eq!(unreadable.recovery(), Some(Recovery::Bug));
    assert_eq!(Error::ResolutionRequired.recovery(), None);
}
