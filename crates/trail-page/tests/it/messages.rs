use trail_jcs::Error as JsonError;
use trail_page::{Error, ValueError};

#[test]
fn every_error_names_the_problem_in_plain_words() {
    let cases = [
        (
            Error::InvalidKey("Ab".to_owned()),
            "\"Ab\" is not a valid field name.",
        ),
        (
            Error::DuplicateKey("title".to_owned()),
            "The field `title` appears twice.",
        ),
        (
            Error::NoOpeningRule,
            "The file does not start with a `---` line.",
        ),
        (
            Error::NoClosingRule,
            "The fields at the top of the file do not end with a `---` line.",
        ),
        (
            Error::NoBlankLine,
            "A blank line must follow the fields at the top of the file.",
        ),
        (
            Error::InvalidLine { line: 4 },
            "Line 4 is not a field, a list item, a comment, or blank.",
        ),
        (
            Error::ItemOutsideList { line: 5 },
            "Line 5 is a list item, but no list starts before it.",
        ),
        (
            Error::UnwritableValue {
                key: "title".to_owned(),
                source: JsonError::TooDeep,
            },
            "Trail cannot write the value of the field `title`.",
        ),
        (
            Error::InvalidValue {
                line: 2,
                key: "title".to_owned(),
                source: ValueError::Empty,
            },
            "Trail cannot read the value of the field `title` on line 2.",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn every_value_error_names_the_problem_in_plain_words() {
    let cases = [
        (ValueError::Empty, "The field has no value."),
        (
            ValueError::UnterminatedString,
            "A quoted string has no end.",
        ),
        (
            ValueError::TextAfterValue,
            "Text follows the value on the same line.",
        ),
        (ValueError::NotAList, "The value must be a list."),
        (ValueError::UnterminatedList, "A list has no end."),
        (
            ValueError::Json(JsonError::InvalidUtf8),
            "The value is not valid JSON.",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}
