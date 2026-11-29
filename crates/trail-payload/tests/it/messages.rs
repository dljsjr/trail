use trail_payload::{Error, FieldName};

#[test]
fn every_error_names_the_member_that_is_wrong() {
    let cases = [
        (
            Error::MissingMember("body"),
            "The change data has no member `body`.",
        ),
        (
            Error::ForbiddenMember("body"),
            "The change data must not have the member `body`.",
        ),
        (
            Error::NoPlacement,
            "The change gives a project or a parent to an item that is not a task.",
        ),
        (
            Error::WrongForm {
                member: "body",
                expected: "a string",
            },
            "The member `body` of the change data is not a string.",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn a_part_name_that_is_not_one_says_which_names_exist() {
    assert_eq!(
        "title"
            .parse::<trail_payload::Part>()
            .unwrap_err()
            .to_string(),
        "A part of an item is body, placement, field:<name>, or relation:<type>:<peer>."
    );
}

#[test]
fn a_reserved_field_name_says_why_it_is_refused() {
    assert_eq!(
        "body".parse::<FieldName>().unwrap_err().to_string(),
        "The name \"body\" is reserved: the task files use it for another purpose."
    );
    assert_eq!(
        "Title".parse::<FieldName>().unwrap_err().to_string(),
        trail_name::InvalidName.to_string()
    );
}
