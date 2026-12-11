// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod acceptance;
mod cache_refresh;
mod citations;
mod conflicts;
mod diagnostics;
mod errors;
mod gc;
mod history;
mod identities;
mod import_legacy;
mod init;
mod md;
mod md_export;
mod merge_causality;
mod moves;
mod opindex;
mod projects;
mod references;
mod rejection;
mod relations;
mod repository;
mod search;
mod sharing;
mod skill;
mod sync;
mod task_files;
mod tasks;
mod write_pin;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;
use trail_testkit::Fixture;

fn compile_preload(fixture: &Fixture, scratch: &Path, source: &str) -> (&'static str, PathBuf) {
    let library = scratch.join("interpose.so");
    let path = scratch.join("interpose.c");
    std::fs::write(&path, source).unwrap();
    let (preload, flags): (_, &[_]) = if cfg!(target_os = "macos") {
        ("DYLD_INSERT_LIBRARIES", &["-dynamiclib"])
    } else {
        ("LD_PRELOAD", &["-shared", "-fPIC", "-ldl"])
    };
    let compile = fixture
        .command("cc", scratch)
        .arg(&path)
        .args(flags)
        .arg("-o")
        .arg(&library)
        .output()
        .unwrap();
    assert!(
        compile.status.success(),
        "{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    (preload, library)
}

pub struct Trail {
    pub fixture: Fixture,
    pub dir: PathBuf,
}

pub struct Run {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Run {
    pub fn of(mut command: Command) -> Self {
        let output = command.output().unwrap();
        Self {
            code: output.status.code().unwrap(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    }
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

    fn backend(&self) -> trail_backend_gix::Git {
        let checked = trail_repository::open(&self.dir).unwrap();
        trail_backend_gix::Git::open(&checked, trail_fsync::Durability::Off).unwrap()
    }

    pub fn run_in(&self, cwd: &Path, args: &[&str]) -> Run {
        let mut command = self.fixture.command(env!("CARGO_BIN_EXE_trail"), cwd);
        command.args(args);
        Run::of(command)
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

    /// Points `refs/trail/data` at a new commit whose config.json holds
    /// `json` and a line feed, and returns the commit ID.
    pub fn replace_config(&self, json: &str) -> String {
        let file = self.fixture.root().join("config.json");
        std::fs::write(&file, format!("{json}\n")).unwrap();
        let blob = self.git(&["hash-object", "-w", file.to_str().unwrap()]);
        let tree = self.git_with_input(&["mktree"], &format!("100644 blob {blob}\tconfig.json\n"));
        let commit = self.git(&["commit-tree", &tree, "-m", "config"]);
        self.git(&["update-ref", "refs/trail/data", &commit]);
        commit
    }

    pub fn git(&self, args: &[&str]) -> String {
        self.git_with_input(args, "")
    }

    fn git_with_input(&self, args: &[&str], input: &str) -> String {
        let mut child = self
            .fixture
            .command("git", &self.dir)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "git {args:?} failed");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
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
