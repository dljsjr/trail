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
        let headline = warning.to_string();
        if self.warned.borrow_mut().insert(headline.clone()) {
            write(&error::warning(&headline, warning));
        }
    }
}

/// A report that stderr can't take is dropped: nothing is left to tell, and
/// the command's exit status still stands.
fn write(report: &str) {
    let _ = io::stderr().write_all(report.as_bytes());
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, fmt};

    use super::*;

    #[test]
    fn a_warning_formats_its_headline_once() {
        #[derive(Debug, Default)]
        struct CountedWarning(Cell<u32>);

        impl Display for CountedWarning {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.set(self.0.get() + 1);
                formatter.write_str("The cache isn't available.")
            }
        }

        impl StdError for CountedWarning {}

        let warning = CountedWarning::default();
        Console::default().warn(&warning);

        assert_eq!(warning.0.get(), 1);
    }
}
