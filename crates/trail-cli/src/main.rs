// `eprint!` panics when stderr is closed: everything goes through `console`.
#![deny(clippy::print_stderr)]

use std::{
    io::{self, Write},
    process::ExitCode,
    rc::Rc,
    sync::Arc,
};

use trail_schema::Schema;

mod advice;
mod args;
mod console;
mod error;
mod md;
mod run;
mod skill;

use args::Cli;
use console::Console;
use error::Error;

fn main() -> ExitCode {
    let schema = Arc::new(Schema::format_1());
    let cli = Cli::parse(&schema);
    let console = Rc::new(Console::default());
    match run::run(cli, console.clone(), schema).and_then(|output| match output {
        run::Output::Line(text) => writeln!(io::stdout(), "{text}").map_err(Error::Output),
        run::Output::Raw(text) => io::stdout()
            .write_all(text.as_bytes())
            .map_err(Error::Output),
        run::Output::Silent => Ok(()),
    }) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => fail(&console, &error),
    }
}

/// clap reports usage errors itself, with exit status 2; every other failure exits with 1.
/// A reader that closed the pipe early, as `head` does, is not a failure: the command ends quietly
/// with 141, the status a shell reports for git and other tools that SIGPIPE ends.
fn fail(console: &Console, error: &Error) -> ExitCode {
    if let Error::Output(output) = error
        && output.kind() == io::ErrorKind::BrokenPipe
    {
        return ExitCode::from(141);
    }
    console.error(error);
    ExitCode::FAILURE
}
