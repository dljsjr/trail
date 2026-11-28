mod acceptance;
mod errors;
mod init;
mod projects;
mod render;
mod tasks;

use std::path::{Path, PathBuf};
use std::process::Output;

use serde_json::Value;
use trail_testkit::Fixture;

pub struct Trail {
    pub fixture: Fixture,
    pub dir: PathBuf,
}

pub struct Run {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Default for Trail {
    fn default() -> Self {
        let fixture = Fixture::new();
        let dir = fixture.git_repo("repo");
        Self { fixture, dir }
    }
}

impl Trail {
    pub fn initialized() -> Self {
        let trail = Self::default();
        trail.ok(&["init"]);
        trail
    }

    pub fn run_in(&self, cwd: &Path, args: &[&str]) -> Run {
        let output: Output = self
            .fixture
            .command(env!("CARGO_BIN_EXE_trail"), cwd)
            .args(args)
            .output()
            .unwrap();
        Run {
            code: output.status.code().unwrap(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    }

    pub fn run(&self, args: &[&str]) -> Run {
        let dir = self.dir.to_str().unwrap();
        let args: Vec<&str> = ["-C", dir]
            .into_iter()
            .chain(args.iter().copied())
            .collect();
        self.run_in(self.fixture.root(), &args)
    }

    /// Runs a command that must succeed and returns its standard output.
    pub fn ok(&self, args: &[&str]) -> String {
        let run = self.run(args);
        assert_eq!(run.code, 0, "{args:?} failed:\n{}", run.stderr);
        assert_eq!(run.stderr, "", "{args:?} wrote to stderr");
        run.stdout
    }

    /// Runs a command with `-f json` and parses its standard output.
    pub fn json(&self, args: &[&str]) -> Value {
        let args: Vec<&str> = ["-f", "json"]
            .into_iter()
            .chain(args.iter().copied())
            .collect();
        let stdout = self.ok(&args);
        assert!(stdout.ends_with('\n') && !stdout[..stdout.len() - 1].contains('\n'));
        serde_json::from_str(&stdout).unwrap()
    }
}
