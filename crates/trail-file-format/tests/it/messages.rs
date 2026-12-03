use trail_file_format::{Error, ValueError};
use trail_jcs::Error as JsonError;

#[test]
fn every_error_names_the_problem_in_plain_words() {
    let cases = [
        (
            Error::InvalidKey("Ab".to_owned()),
            "`Ab` isn't a valid field name",
        ),
        (
            Error::DuplicateKey("title".to_owned()),
            "Field `title` appears twice",
        ),
        (
            Error::NoOpeningRule,
            "The file doesn't start with a `---` line",
        ),
        (
            Error::NoClosingRule,
            "The fields at the top don't end with a `---` line",
        ),
        (
            Error::NoBlankLine,
            "The fields must be followed by a blank line",
        ),
        (
            Error::InvalidLine { line: 4 },
            "Line 4 isn't a field, a list item, a comment, or blank",
        ),
        (
            Error::MalformedConflict { line: 2 },
            "The conflict block on line 2 has invalid markers",
        ),
        (
            Error::MisplacedConflict { line: 4 },
            "The conflict block on line 4 is in the wrong place",
        ),
        (
            Error::InvalidConflictValue { line: 2 },
            "The conflict block on line 2 has an invalid value",
        ),
        (
            Error::ConflictSideCount { count: 1 },
            "A conflict block needs at least two sides, but has 1",
        ),
        (
            Error::ItemOutsideList { line: 5 },
            "Line 5 is a list item outside a list",
        ),
        (
            Error::UnwritableValue {
                key: "title".to_owned(),
                source: JsonError::TooDeep,
            },
            "Couldn't write the value of field `title`",
        ),
        (
            Error::InvalidValue {
                line: 2,
                key: "title".to_owned(),
                source: ValueError::Empty,
            },
            "Couldn't read the value of field `title` on line 2",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn every_value_error_names_the_problem_in_plain_words() {
    let cases = [
        (ValueError::Empty, "The field has no value"),
        (
            ValueError::UnterminatedString,
            "A quoted string isn't closed",
        ),
        (
            ValueError::TextAfterValue,
            "There's text after the value on the same line",
        ),
        (ValueError::NotAList, "The value must be a list"),
        (ValueError::UnterminatedList, "A list isn't closed"),
        (
            ValueError::Json(JsonError::InvalidUtf8),
            "The value isn't valid JSON",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn a_field_name_with_a_control_character_is_shown_escaped() {
    assert_eq!(
        Error::InvalidKey("a\nb".to_owned()).to_string(),
        "`a\\nb` isn't a valid field name"
    );
}
