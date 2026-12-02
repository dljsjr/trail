mod push;

pub use push::{PushRef, PushReport, Rejection, push};

use std::{
    fmt, io,
    path::Path,
    process::{Command, ExitStatus, Output},
};

use trail_fsync::Durability;
use trail_git_config::ConfiguredRemote;
use trail_layout::{RemoteName, STORE_REF_PREFIX};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Couldn't start `git fetch` for remote `{remote}`")]
    FetchSpawn {
        remote: RemoteName,
        #[source]
        source: io::Error,
    },
    #[error("Couldn't fetch Trail data from Git remote `{remote}`")]
    FetchFailed {
        remote: RemoteName,
        #[source]
        source: GitExit,
    },
    #[error(transparent)]
    UnsafePushTracking(trail_git_config::Error),
    #[error("Can't push to Git remote `{remote}` after comparing Trail data with `{compared}`")]
    PushPermitMismatch {
        remote: RemoteName,
        compared: RemoteName,
    },
    #[error("Couldn't start `git push` for remote `{remote}`")]
    PushSpawn {
        remote: RemoteName,
        #[source]
        source: io::Error,
    },
    #[error("Couldn't push Trail data to Git remote `{remote}`")]
    PushFailed {
        remote: RemoteName,
        #[source]
        source: GitExit,
    },
    #[error("`git push` reported an unexpected ref status: {}", String::from_utf8_lossy(.0).escape_debug())]
    UnexpectedPushStatus(Vec<u8>),
}

#[derive(Debug, thiserror::Error)]
pub struct GitExit {
    pub status: ExitStatus,
    pub stderr: Vec<u8>,
}

impl fmt::Display for GitExit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.status.code() {
            Some(code) => write!(f, "Git exited with status {code}"),
            None => write!(f, "Git didn't exit normally ({})", self.status),
        }
    }
}

impl From<Output> for GitExit {
    fn from(output: Output) -> Self {
        Self {
            status: output.status,
            stderr: output.stderr,
        }
    }
}

pub fn fetch(remote: &ConfiguredRemote<'_>, durability: Durability) -> Result<(), Error> {
    let output = fetch_command(remote.git_dir(), remote.name(), durability)
        .current_dir(remote.working_dir())
        .output()
        .map_err(|source| Error::FetchSpawn {
            remote: remote.name().clone(),
            source,
        })?;
    if output.status.success() {
        Ok(())
    } else {
        Err(Error::FetchFailed {
            remote: remote.name().clone(),
            source: output.into(),
        })
    }
}

fn fetch_command(git_dir: &Path, remote: &RemoteName, durability: Durability) -> Command {
    let local = format!("{STORE_REF_PREFIX}*");
    let tracking = format!("{}*", remote.tracking_prefix());
    let mut git = git_command(git_dir);
    git.args(["-c", "fetch.writeCommitGraph=false"]);
    if durability != Durability::Off {
        let method = if durability == Durability::Ordered && cfg!(target_os = "macos") {
            "core.fsyncMethod=writeout-only"
        } else {
            "core.fsyncMethod=batch"
        };
        git.args(["-c", "core.fsync=objects,derived-metadata", "-c", method]);
    }
    git.args([
        "fetch",
        "--quiet",
        "--refmap=",
        "--no-tags",
        "--no-write-fetch-head",
        "--no-recurse-submodules",
        "--no-filter",
        "--no-auto-maintenance",
        "--prune",
    ]);
    git.arg(format!("--negotiation-tip={local}"))
        .arg(format!("--negotiation-tip={tracking}"))
        .arg(remote.as_str())
        .arg(format!("+{local}:{tracking}"));
    git
}

fn git_command(git_dir: &Path) -> Command {
    let mut git = Command::new("git");
    git.arg("--git-dir")
        .arg(git_dir)
        .args(["-c", "core.hooksPath=/dev/null"]);
    git
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fetch_flushes_objects_but_not_tracking_refs_when_durability_is_on() {
        let remote = "origin".parse().unwrap();
        for (durability, method) in [
            (Durability::Full, "core.fsyncMethod=batch"),
            (
                Durability::Ordered,
                if cfg!(target_os = "macos") {
                    "core.fsyncMethod=writeout-only"
                } else {
                    "core.fsyncMethod=batch"
                },
            ),
        ] {
            let command = fetch_command(Path::new("/repo/.git"), &remote, durability);
            let args = command.get_args().collect::<Vec<_>>();
            assert!(
                args.windows(5).any(|args| args
                    == [
                        "-c",
                        "core.fsync=objects,derived-metadata",
                        "-c",
                        method,
                        "fetch"
                    ]),
                "{args:?}"
            );
        }
    }

    #[test]
    fn fetch_is_limited_to_the_named_remotes_tracking_namespace() {
        let remote = "Fork-1".parse().unwrap();
        let command = fetch_command(Path::new("/repo/.git"), &remote, Durability::Off);

        assert_eq!(command.get_program(), "git");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [
                "--git-dir",
                "/repo/.git",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "fetch.writeCommitGraph=false",
                "fetch",
                "--quiet",
                "--refmap=",
                "--no-tags",
                "--no-write-fetch-head",
                "--no-recurse-submodules",
                "--no-filter",
                "--no-auto-maintenance",
                "--prune",
                "--negotiation-tip=refs/trail/*",
                "--negotiation-tip=refs/trail-remotes/Fork-1/*",
                "Fork-1",
                "+refs/trail/*:refs/trail-remotes/Fork-1/*",
            ]
        );
    }
}
