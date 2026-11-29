use trail_id::OpId;
use trail_log::Error;

fn id(digit: char) -> OpId {
    digit.to_string().repeat(52).parse().unwrap()
}

#[test]
fn every_error_names_the_change_that_breaks_the_history() {
    let (a, b) = (id('0'), id('g'));
    let cases = [
        (Error::Empty, "The history is empty.".to_owned()),
        (
            Error::FirstNotCreate(a),
            format!("The first change {a} does not create the item."),
        ),
        (
            Error::SecondCreate(a),
            format!("The change {a} creates the item again."),
        ),
        (
            Error::OtherEntity(a),
            format!("The change {a} belongs to another item."),
        ),
        (
            Error::OtherType(a),
            format!("The change {a} is for another kind of item."),
        ),
        (
            Error::Duplicate(a),
            format!("The change {a} appears twice."),
        ),
        (
            Error::ResolvesNoConflict {
                operation: a,
                resolved: b,
            },
            format!("The change {a} resolves {b}, which is not a conflict."),
        ),
        (
            Error::NamesUnknownOperation {
                conflict: a,
                named: b,
            },
            format!("The conflict {a} names the unknown change {b}."),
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
        source: trail_payload::Error::NoPlacement,
    };

    assert_eq!(
        error.to_string(),
        format!("The change {a} has invalid data.")
    );
}
