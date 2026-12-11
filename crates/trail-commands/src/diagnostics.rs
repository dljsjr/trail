use std::{
    error::Error as StdError,
    fmt::{self, Display},
    num::NonZeroUsize,
};

#[derive(Debug)]
pub enum DivergenceWarning {
    Filtered(NonZeroUsize),
    Synced(NonZeroUsize),
}

impl Display for DivergenceWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Filtered(count) if count.get() == 1 => {
                f.write_str("1 task has no project because its parents form a cycle.")
            }
            Self::Filtered(count) => write!(
                f,
                "{count} tasks have no project because their parents form a cycle."
            ),
            Self::Synced(count) if count.get() == 1 => {
                f.write_str("This sync left 1 task without a project: its parents form a cycle.")
            }
            Self::Synced(count) => write!(
                f,
                "This sync left {count} tasks without a project: their parents form a cycle."
            ),
        }
    }
}

impl StdError for DivergenceWarning {}

/// Where a command reports what isn't its result. A report that can't be
/// delivered changes nothing about the command, so none of these can fail.
pub trait Diagnostics {
    /// What the command waits for.
    fn progress(&self, message: &dyn Display);

    /// Something the user should know that doesn't stop the command.
    fn warn(&self, warning: &(dyn StdError + 'static));
}

impl Diagnostics for () {
    fn progress(&self, _: &dyn Display) {}

    fn warn(&self, _: &(dyn StdError + 'static)) {}
}
