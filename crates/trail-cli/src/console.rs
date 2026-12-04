//! The one writer of stderr.

use std::io::{self, Write};

/// A report that stderr can't take is dropped: nothing is left to tell, and
/// the command's exit status still stands.
pub fn write(report: &str) {
    let _ = io::stderr().write_all(report.as_bytes());
}
