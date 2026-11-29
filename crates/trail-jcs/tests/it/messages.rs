use trail_jcs::Error;

#[test]
fn every_error_names_the_problem_in_plain_words() {
    let cases = [
        (Error::InvalidUtf8, "The text is not valid UTF-8."),
        (
            Error::Syntax {
                offset: 7,
                expected: "a digit",
            },
            "Invalid JSON at byte 7: expected a digit.",
        ),
        (
            Error::LoneSurrogate { offset: 3 },
            "The escape at byte 3 is half of a Unicode pair.",
        ),
        (
            Error::NumberOutOfRange { offset: 5 },
            "The number at byte 5 is too large.",
        ),
        (
            Error::DuplicateMember {
                name: "a".to_owned(),
            },
            "The member name \"a\" appears twice.",
        ),
        (Error::TooDeep, "The JSON has more than 128 levels."),
        (
            Error::NotCanonical,
            "The JSON is not in the exact form that Trail writes.",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}
