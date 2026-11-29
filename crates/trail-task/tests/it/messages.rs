use std::error::Error as _;

use trail_task::{Body, Error, Title};

#[test]
fn every_error_says_what_to_change() {
    let cases = [
        (Error::Title, "A task title cannot be empty."),
        (
            Error::Body,
            "A task description cannot contain \\r. Use \\n for line breaks.",
        ),
        (
            Error::ParentRequired,
            "A subtask needs a parent. Other tasks cannot have one.",
        ),
        (
            Error::ParentProject,
            "A subtask must be in the same project as its parent.",
        ),
        (
            Error::ParentKind,
            "The parent of a subtask must be a task or a bug.",
        ),
        (
            Error::ResolutionRequired,
            "A completed task needs a resolution. Use `trail task complete <task> --resolution DONE`.",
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
        "A task title cannot be empty."
    );
    assert_eq!(
        "a\r\nb".parse::<Body>().unwrap_err().to_string(),
        "A task description cannot contain \\r. Use \\n for line breaks."
    );
}

#[test]
fn a_title_with_a_line_break_shows_the_rule_as_its_own_message() {
    let error = "two\nlines".parse::<Title>().unwrap_err();

    assert_eq!(error.to_string(), "Use one line of text.");
    assert!(error.source().is_none());
}
