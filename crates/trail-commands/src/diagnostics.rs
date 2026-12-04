use std::{error::Error as StdError, fmt::Display};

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
