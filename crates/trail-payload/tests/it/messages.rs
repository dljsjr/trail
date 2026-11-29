use trail_payload::Error;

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
            "Only a task has a project and a parent.",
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
