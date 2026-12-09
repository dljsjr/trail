use trail_id::OpId;
use trail_log::Error;
use trail_op::RecordOrderError;

fn id(digit: char) -> OpId {
    digit.to_string().repeat(52).parse().unwrap()
}

#[test]
fn every_error_names_the_change_that_breaks_the_history() {
    let (a, b) = (id('0'), id('g'));
    let cases = [
        (
            RecordOrderError::Empty.into(),
            "The history is empty".to_owned(),
        ),
        (
            Error::FirstNotCreate(a),
            format!("The first change, {a}, doesn't create the item"),
        ),
        (
            Error::SecondCreate(a),
            format!("Change {a} creates the item a second time"),
        ),
        (
            Error::OtherEntity(a),
            format!("Change {a} belongs to another item"),
        ),
        (
            Error::OtherType(a),
            format!("Change {a} is for another kind of item"),
        ),
        (
            RecordOrderError::Duplicate(a).into(),
            format!("Change {a} appears twice"),
        ),
        (
            Error::ResolvesNoConflict {
                operation: a,
                resolved: b,
            },
            format!("Change {a} resolves {b}, which isn't a conflict"),
        ),
        (
            Error::NamesUnknownOperation {
                conflict: a,
                named: b,
            },
            format!("Conflict {a} names an unknown change, {b}"),
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn a_change_with_bad_data_names_the_change() {
    let a = id('0');
    let error = Error::InvalidPayload {
        operation: a,
        source: trail_payload::Error::MissingMember("placement"),
    };

    assert_eq!(error.to_string(), format!("Change {a} has invalid data"));
}
