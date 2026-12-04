use trail_id::OpId;
use trail_prolly::{ChunkName, Error};
use trail_recovery::{Recover, Recovery};

fn id(digit: char) -> OpId {
    digit.to_string().repeat(52).parse().unwrap()
}

#[test]
fn each_error_says_what_is_wrong_with_the_history() {
    let change = id('0');
    let part = ChunkName::new(1, change);
    let cases = [
        (Error::EmptyLog, "The history is empty".to_owned()),
        (
            Error::EmptyAppend,
            "An append needs at least one change".to_owned(),
        ),
        (
            Error::NonCanonical,
            "The history parts aren't arranged the way Trail writes them".to_owned(),
        ),
        (
            Error::InvalidSpine,
            "The history's index isn't valid".to_owned(),
        ),
        (
            Error::OutOfOrder(change),
            format!("Change {change} doesn't come after the change before it"),
        ),
        (
            Error::NameCollision(part.clone()),
            format!("More than one history part is named {part}"),
        ),
        (
            Error::MissingLineFeed(part.clone()),
            format!("History part {part} doesn't end with a newline"),
        ),
        (
            Error::Record {
                chunk: part.clone(),
                line: 3,
                source: trail_op::Error::NotAnObject,
            },
            format!("Couldn't read line 3 of history part {part}"),
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn an_empty_append_is_a_bug_and_a_newer_change_needs_a_newer_trail() {
    assert_eq!(Error::EmptyAppend.recovery(), Some(Recovery::Bug));
    assert_eq!(
        Error::NewerOperation(trail_op::NewerData).recovery(),
        Some(Recovery::UpdateTrail)
    );
    assert_eq!(Error::NonCanonical.recovery(), None);
}
