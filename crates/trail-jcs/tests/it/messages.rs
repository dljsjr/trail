use trail_jcs::Error;

#[test]
fn every_error_names_the_problem_in_plain_words() {
    let cases = [
        (Error::InvalidUtf8, "The text isn't valid UTF-8"),
        (
            Error::Syntax {
                offset: 7,
                expected: "a digit",
            },
            "Invalid JSON at byte 7: expected a digit",
        ),
        (
            Error::LoneSurrogate { offset: 3 },
            "The \\u escape at byte 3 is half of a surrogate pair",
        ),
        (
            Error::NumberOutOfRange { offset: 5 },
            "The number at byte 5 is too large",
        ),
        (
            Error::DuplicateMember {
                name: "a".to_owned(),
            },
            "Key `a` appears twice",
        ),
        (
            Error::TooDeep,
            "The JSON is nested more than 128 levels deep",
        ),
        (
            Error::NotCanonical,
            "The JSON isn't in the exact form Trail writes",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn a_key_with_a_control_character_is_shown_escaped() {
    assert_eq!(
        Error::DuplicateMember {
            name: "a\nb".to_owned()
        }
        .to_string(),
        "Key `a\\nb` appears twice"
    );
}
