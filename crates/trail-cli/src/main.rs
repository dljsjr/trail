use std::{
    io::{self, Write},
    process::ExitCode,
};

use clap::Parser;

mod args;
mod error;
mod run;

use args::Cli;
use error::Error;

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) if !error.use_stderr() => {
            print!("{error}");
            return ExitCode::SUCCESS;
        }
        Err(error) => return fail(&Error::from(error)),
    };
    match run::run(cli).and_then(|output| writeln!(io::stdout(), "{output}").map_err(Error::Output))
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => fail(&error),
    }
}

fn fail(error: &Error) -> ExitCode {
    eprint!("{}", error.report());
    ExitCode::from(error.exit_status())
}
