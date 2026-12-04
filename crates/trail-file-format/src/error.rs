#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("`{}` isn't a valid field name", .0.escape_debug())]
    InvalidKey(String),
    #[error("Unknown field `{0}`")]
    UnknownKey(String),
    #[error("Field `{0}` appears twice")]
    DuplicateKey(String),
    #[error("The file doesn't start with a `---` line")]
    NoOpeningRule,
    #[error("The fields at the top don't end with a `---` line")]
    NoClosingRule,
    #[error("The fields must be followed by a blank line")]
    NoBlankLine,
    #[error("Line {line} isn't a field, a list item, a comment, or blank")]
    InvalidLine { line: usize },
    #[error("The conflict block on line {line} has invalid markers")]
    MalformedConflict { line: usize },
    #[error("The conflict block on line {line} is in the wrong place")]
    MisplacedConflict { line: usize },
    #[error("The conflict block on line {line} has an invalid value")]
    InvalidConflictValue { line: usize },
    #[error("Line {line} is a list item outside a list")]
    ItemOutsideList { line: usize },
    #[error("A conflict block needs at least two sides, but has {count}")]
    ConflictSideCount { count: usize },
    #[error("Couldn't write the value of field `{key}`")]
    UnwritableValue {
        key: String,
        #[source]
        source: trail_jcs::Error,
    },
    #[error("Couldn't read the value of field `{key}` on line {line}")]
    InvalidValue {
        line: usize,
        key: String,
        #[source]
        source: ValueError,
    },
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ValueError {
    #[error("The field has no value")]
    Empty,
    #[error("A quoted string isn't closed")]
    UnterminatedString,
    #[error("There's text after the value on the same line")]
    TextAfterValue,
    #[error("The value must be a list")]
    NotAList,
    #[error("A list isn't closed")]
    UnterminatedList,
    #[error("The value isn't valid JSON")]
    Json(#[source] trail_jcs::Error),
}
