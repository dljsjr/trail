use crate::Error;

/// The deepest nesting of objects and arrays that a record may have, so that a
/// reader can bound its recursion: the top-level value is depth 1 and each nested
/// object or array adds 1.
pub const MAX_DEPTH: usize = 128;

/// The depth inside one more container than `depth` containers deep.
pub(crate) fn enter(depth: usize) -> Result<usize, Error> {
    if depth == MAX_DEPTH {
        return Err(Error::TooDeep);
    }
    Ok(depth + 1)
}
