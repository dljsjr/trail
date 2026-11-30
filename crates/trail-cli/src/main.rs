use std::{
    io::{self, Write},
    process::ExitCode,
};

use clap::Parser;

mod advice;
mod args;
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
fn fail(error: &Error) -> ExitCode {
    eprint!("{}", error.report());
    ExitCode::FAILURE
}
