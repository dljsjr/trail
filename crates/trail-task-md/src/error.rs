#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Yaml(#[from] trail_yaml::Error),
    #[error("Field `{key}` on line {line} has no value")]
    NoValue {
        line: usize,
        key: String,
        /// Whether the key holds a list of task references.
        list: bool,
    },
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
    #[error("The conflict block on line {line} has invalid markers")]
    MalformedConflict { line: usize },
    #[error("The conflict block on line {line} is in the wrong place")]
    MisplacedConflict { line: usize },
    #[error("The conflict block on line {line} has an invalid value")]
    InvalidConflictValue { line: usize },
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
    #[error("The value must be a list of task keys or IDs")]
    NotAList,
    #[error("The value must be text")]
    NotText,
    #[error("`{}` isn't a task reference", .reference.escape_debug())]
    TaskReference {
        reference: String,
        #[source]
        source: trail_keys::InvalidTaskRef,
    },
    #[error("`{}` isn't a project key or ID", .0.escape_debug())]
    ProjectReference(String),
    #[error("The kind isn't in Trail's vocabulary")]
    Kind(#[from] trail_schema::UnknownValue),
}
