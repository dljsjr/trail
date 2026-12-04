//! The one writer of stderr.

use std::{
    cell::RefCell,
    collections::BTreeSet,
    error::Error as StdError,
    fmt::Display,
    io::{self, Write},
};

use trail_commands::Diagnostics;

use crate::error::{self, Error};

/// What one command tells its user on stderr.
#[derive(Default)]
pub struct Console {
    warned: RefCell<BTreeSet<String>>,
}

impl Console {
    pub fn error(&self, error: &Error) {
        write(&error.report());
    }
}

impl Diagnostics for Console {
    fn progress(&self, message: &dyn Display) {
        write(&format!("{message}\n"));
    }

    /// Says each warning once: several parts of a command can run into the
    /// same trouble.
    fn warn(&self, warning: &(dyn StdError + 'static)) {
        if self.warned.borrow_mut().insert(warning.to_string()) {
            write(&error::warning(warning));
        }
    }
}

/// A report that stderr can't take is dropped: nothing is left to tell, and
/// the command's exit status still stands.
fn write(report: &str) {
    let _ = io::stderr().write_all(report.as_bytes());
}
