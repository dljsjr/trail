// SPDX-License-Identifier: AGPL-3.0-only

// This crate never ships, so it may stop at a failure (AGENTS.md).
#![allow(clippy::panic, clippy::unwrap_used)]

mod display_key;
mod gc;
mod gix_fixture;
pub mod projection;

pub use display_key::{KeyRow, whole_board_key};
pub use gc::FrozenGc;
pub use gix_fixture::GixFixture;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

mod records;

pub use records::{append_records, append_unchecked_record, merge_commit, replace_log};

pub struct Fixture {
    _directory: tempfile::TempDir,
    root: PathBuf,
}

impl Default for Fixture {
    fn default() -> Self {
        Self::new()
    }
}

impl Fixture {
    pub fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        std::fs::write(
            root.join("gitconfig"),
            "[user]\n\tname = Test User\n\temail = test@example.com\n",
        )
        .unwrap();
        std::fs::write(root.join("jj.toml"), "").unwrap();
        Self {
            _directory: directory,
            root,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn command(&self, program: impl AsRef<std::ffi::OsStr>, cwd: &Path) -> Command {
        let mut command = Command::new(program);
        for (key, _) in std::env::vars_os() {
            if key
                .to_str()
                .is_some_and(|key| key.starts_with("GIT_") || key.starts_with("JJ_"))
            {
                command.env_remove(key);
            }
        }
        command
            .current_dir(cwd)
            .env("GIT_CONFIG_GLOBAL", self.root.join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("XDG_CONFIG_HOME", self.root.join("xdg"))
            .env("JJ_CONFIG", self.root.join("jj.toml"))
            .env("JJ_USER", "Test User")
            .env("JJ_EMAIL", "test@example.com");
        command
    }

    pub fn git(&self, cwd: &Path, args: &[&str]) -> Output {
        self.run("git", cwd, args)
    }

    pub fn jj(&self, cwd: &Path, args: &[&str]) -> Output {
        self.run("jj", cwd, args)
    }

    pub fn git_repo(&self, name: &str) -> PathBuf {
        let repo = self.root.join(name);
        self.git(self.root(), &["init", "-q", name]);
        self.git(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
        repo
    }

    pub fn git_worktree(&self, repo: &Path, name: &str) -> PathBuf {
        self.git(repo, &["worktree", "add", "-q", &format!("../{name}")]);
        self.root.join(name)
    }

    pub fn bare_repo(&self, name: &str) -> PathBuf {
        self.git(self.root(), &["init", "-q", "--bare", name]);
        self.root.join(name)
    }

    pub fn jj_repo(&self, name: &str, colocated: bool) -> PathBuf {
        let mode = if colocated {
            "--colocate"
        } else {
            "--no-colocate"
        };
        self.jj(self.root(), &["git", "init", mode, name]);
        self.root.join(name)
    }

    pub fn jj_workspace(&self, repo: &Path, name: &str) -> PathBuf {
        self.jj(
            repo,
            &["workspace", "add", "--name", name, &format!("../{name}")],
        );
        self.root.join(name)
    }

    fn run(&self, program: &str, cwd: &Path, args: &[&str]) -> Output {
        let output = self.command(program, cwd).args(args).output().unwrap();
        assert!(
            output.status.success(),
            "{program} {args:?} in {} failed with {}:\n{}",
            cwd.display(),
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        output
    }
}
