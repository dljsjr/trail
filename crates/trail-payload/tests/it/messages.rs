use trail_payload::{Error, FieldName};

#[test]
fn every_error_names_the_member_that_is_wrong() {
    let cases = [
        (
            Error::MissingMember("body"),
            "The change data is missing key `body`",
        ),
        (
            Error::ForbiddenMember("body"),
            "The change data has key `body`, which isn't allowed",
        ),
        (
            Error::UnknownMember("later".to_owned()),
            "The change data has unexpected key `later`",
        ),
        (
            Error::WrongForm {
                member: "body",
                expected: "a string",
            },
            "Key `body` in the change data isn't a string",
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
        "Not a valid part: expected body, field:<name>, or relation:<type>:<peer>"
    );
}

#[test]
fn a_reserved_field_name_says_why_it_is_refused() {
    assert_eq!(
        "body".parse::<FieldName>().unwrap_err().to_string(),
        "The name `body` is reserved"
    );
    assert_eq!(
        "Title".parse::<FieldName>().unwrap_err().to_string(),
        trail_name_grammar::InvalidName.to_string()
    );
}
