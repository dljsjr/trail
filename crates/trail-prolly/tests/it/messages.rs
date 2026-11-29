use trail_id::OpId;
use trail_prolly::{ChunkName, Error};

fn id(digit: char) -> OpId {
    digit.to_string().repeat(52).parse().unwrap()
}

#[test]
fn each_error_says_what_is_wrong_with_the_history() {
    let change = id('0');
    let part = ChunkName::new(1, change);
    let cases = [
        (Error::EmptyLog, "The history is empty.".to_owned()),
        (
            Error::EmptyAppend,
            "An append needs at least one change.".to_owned(),
        ),
        (
            Error::NonCanonical,
            "The history parts are not arranged the way Trail writes them.".to_owned(),
        ),
        (
            Error::InvalidSpine,
            "The index of the history is not valid.".to_owned(),
        ),
        (
            Error::OutOfOrder(change),
            format!("The change {change} does not come after the last change."),
        ),
        (
            Error::NameCollision(part.clone()),
            format!("More than one history part has this name: {part}"),
        ),
        (
            Error::MissingLineFeed(part.clone()),
            format!("The history part {part} does not end with a line feed."),
        ),
        (
            Error::Record {
                chunk: part.clone(),
                line: 3,
                source: trail_op::Error::NotAnObject,
            },
            format!("Cannot read line 3 of the history part {part}."),
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}
