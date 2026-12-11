use std::{
    env,
    process::{Command, ExitCode},
};

const CHECKS: &[&[&str]] = &[
    &["nextest", "run", "--workspace"],
    &[
        "clippy",
        "--workspace",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ],
    &["fmt", "--check"],
    &["deny", "--offline", "check"],
];

fn main() -> ExitCode {
    if !env::args_os().skip(1).eq(["ci"]) {
        eprintln!("Usage: cargo xtask ci");
        return ExitCode::FAILURE;
    }
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut failed = Vec::new();
    for args in CHECKS {
        let failure = match Command::new(&cargo).args(*args).status() {
            Ok(status) if status.success() => continue,
            Ok(_) => format!("`cargo {}`", args.join(" ")),
            Err(error) => format!("`cargo {}` ({error})", args.join(" ")),
        };
        failed.push(failure);
    }
    if failed.is_empty() {
        ExitCode::SUCCESS
    } else {
        eprintln!("Error: Checks failed: {}", failed.join(", "));
        ExitCode::FAILURE
    }
}
