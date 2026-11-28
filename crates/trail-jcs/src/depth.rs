use crate::Error;

/// The deepest nesting of objects and arrays that a record may have: the top-level
/// value is depth 1 and each nested object or array adds 1 (storage spec 3.2).
pub const MAX_DEPTH: usize = 128;

/// The depth inside one more container than `depth` containers deep.
pub(crate) fn enter(depth: usize) -> Result<usize, Error> {
    if depth == MAX_DEPTH {
        return Err(Error::TooDeep);
    }
    Ok(depth + 1)
}
