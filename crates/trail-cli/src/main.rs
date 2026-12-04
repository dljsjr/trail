// `eprint!` panics when stderr is closed: everything goes through `console`.
#![deny(clippy::print_stderr)]

use std::{
    io::{self, Write},
    process::ExitCode,
};

use clap::Parser;

mod advice;
mod args;
mod console;
mod error;
mod run;

use args::Cli;
use error::Error;

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run::run(cli).and_then(|output| writeln!(io::stdout(), "{output}").map_err(Error::Output))
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => fail(&error),
    }
}

/// clap reports usage errors itself, with exit status 2; every other failure exits with 1 (SDD 10).
/// A reader that closed the pipe early, as `head` does, is not a failure: the command ends quietly
/// with 141, the status a shell reports for git and other tools that SIGPIPE ends.
fn fail(error: &Error) -> ExitCode {
    if let Error::Output(output) = error
        && output.kind() == io::ErrorKind::BrokenPipe
    {
        return ExitCode::from(141);
    }
    console::write(&error.report());
    ExitCode::FAILURE
}
