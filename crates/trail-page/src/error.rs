#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("{0:?} is not a valid field name.")]
    InvalidKey(String),
    #[error("The field `{0}` appears twice.")]
    DuplicateKey(String),
    #[error("The file does not start with a `---` line.")]
    NoOpeningRule,
    #[error("The fields at the top do not end with a `---` line.")]
    NoClosingRule,
    #[error("A blank line must follow the fields.")]
    NoBlankLine,
    #[error("Line {line} is not a field, a list item, a comment, or blank.")]
    InvalidLine { line: usize },
    #[error("Line {line} is a list item outside a list.")]
    ItemOutsideList { line: usize },
    #[error("Cannot write the value of the field `{key}`.")]
    UnwritableValue {
        key: String,
        #[source]
        source: trail_jcs::Error,
    },
    #[error("Cannot read the value of the field `{key}` on line {line}.")]
    InvalidValue {
        line: usize,
        key: String,
        #[source]
        source: ValueError,
    },
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ValueError {
    #[error("The field has no value.")]
    Empty,
    #[error("A quoted string has no end.")]
    UnterminatedString,
    #[error("Text follows the value on the same line.")]
    TextAfterValue,
    #[error("The value must be a list.")]
    NotAList,
    #[error("A list has no end.")]
    UnterminatedList,
    #[error("The value is not valid JSON.")]
    Json(#[source] trail_jcs::Error),
}
