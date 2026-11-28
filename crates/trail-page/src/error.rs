#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("{0:?} is not a key")]
    InvalidKey(String),
    #[error("the key `{0}` occurs twice")]
    DuplicateKey(String),
    #[error("the page does not start with a `---` line")]
    NoOpeningRule,
    #[error("the frontmatter has no closing `---` line")]
    NoClosingRule,
    #[error("a blank line must follow the frontmatter")]
    NoBlankLine,
    #[error("line {line} is not a key and value, a list item, a comment, or blank")]
    InvalidLine { line: usize },
    #[error("line {line}: a list item has no list")]
    ItemOutsideList { line: usize },
    #[error("the value of `{key}` cannot be written")]
    UnwritableValue {
        key: String,
        #[source]
        source: trail_jcs::Error,
    },
    #[error("line {line}: the value of `{key}` cannot be read")]
    InvalidValue {
        line: usize,
        key: String,
        #[source]
        source: ValueError,
    },
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ValueError {
    #[error("there is no value")]
    Empty,
    #[error("a quoted string has no end")]
    UnterminatedString,
    #[error("text follows the value")]
    TextAfterValue,
    #[error("a list is expected")]
    NotAList,
    #[error("a list has no end")]
    UnterminatedList,
    #[error("not valid JSON")]
    Json(#[source] trail_jcs::Error),
}
