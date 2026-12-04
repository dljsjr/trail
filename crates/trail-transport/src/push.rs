use std::{path::Path, process::Command};

use trail_config::PushPermit;
use trail_git_config::GitConfig;
use trail_layout::{DATA_REF, RemoteName};

use crate::{Error, git_command};

#[derive(Debug, PartialEq, Eq)]
pub struct PushReport {
    pub status: PushStatus,
    pub stderr: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PushStatus {
    Updated,
    UpToDate,
    Refused { kind: Rejection, reason: String },
}

#[derive(Debug, PartialEq, Eq)]
pub enum Rejection {
    RemoteMoved,
    Other,
}

/// Push the data ref without force to the remote that `permit` names.
pub fn push(config: &GitConfig, permit: PushPermit) -> Result<PushReport, Error> {
    let name = permit.remote();
    let remote = config.remote(name).map_err(Error::Remote)?;
    remote
        .check_push_tracking()
        .map_err(Error::UnsafePushTracking)?;
    let output = push_command(remote.git_dir(), name)
        .current_dir(remote.working_dir())
        .output()
        .map_err(|source| Error::PushSpawn {
            remote: name.clone(),
            source,
        })?;
    let mut statuses = output
        .stdout
        .split(|&byte| byte == b'\n')
        .filter_map(|line| parse_ref(line).transpose());
    let status = statuses.next().transpose()?;
    if let Some(extra) = statuses.next() {
        extra?;
        return Err(Error::ExtraPushStatus);
    }
    match status {
        Some(status @ PushStatus::Refused { .. }) => Ok(PushReport {
            status,
            stderr: output.stderr,
        }),
        Some(status) if output.status.success() => Ok(PushReport {
            status,
            stderr: output.stderr,
        }),
        None if output.status.success() => Err(Error::MissingPushStatus),
        _ => Err(Error::PushFailed {
            remote: name.clone(),
            source: output.into(),
        }),
    }
}

fn parse_ref(line: &[u8]) -> Result<Option<PushStatus>, Error> {
    let [flag, b'\t', fields @ ..] = line else {
        return Ok(None);
    };
    let unexpected = || Error::UnexpectedPushStatus(line.to_vec());
    let mut fields = fields.splitn(2, |&byte| byte == b'\t');
    let pair = fields.next().ok_or_else(unexpected)?;
    let summary = fields.next().ok_or_else(unexpected)?;
    let mut names = pair.splitn(2, |&byte| byte == b':');
    let from = names.next().ok_or_else(unexpected)?;
    let to = names.next().ok_or_else(unexpected)?;
    if from != to || to != DATA_REF.as_bytes() {
        return Err(unexpected());
    }
    let status = match flag {
        b'=' => PushStatus::UpToDate,
        b' ' | b'*' => PushStatus::Updated,
        b'!' => {
            let kind = match summary {
                b"[rejected] (non-fast-forward)" | b"[rejected] (fetch first)" => {
                    Rejection::RemoteMoved
                }
                _ => Rejection::Other,
            };
            PushStatus::Refused {
                kind,
                reason: String::from_utf8_lossy(summary).into_owned(),
            }
        }
        _ => return Err(unexpected()),
    };
    Ok(Some(status))
}

fn push_command(git_dir: &Path, name: &RemoteName) -> Command {
    let mut git = git_command(git_dir);
    git.env("LC_ALL", "C")
        .arg("-c")
        .arg(format!("remote.{name}.mirror=false"))
        .args([
            "-c",
            "push.pushOption=",
            "push",
            "--porcelain",
            "--no-follow-tags",
            "--no-recurse-submodules",
            "--signed=false",
            name.as_str(),
        ])
        .arg(format!("{DATA_REF}:{DATA_REF}"));
    git
}

#[cfg(test)]
mod tests {
    use super::*;
    use trail_testkit::Fixture;

    #[test]
    fn a_forced_update_is_not_a_valid_status_for_a_trail_push() {
        let f = Fixture::new();
        let local = f.git_repo("local");
        let upstream = f.bare_repo("remote");
        f.git(
            &local,
            &["remote", "add", "fork", upstream.to_str().unwrap()],
        );
        f.git(&local, &["commit", "--allow-empty", "-m", "Advanced"]);
        f.git(&local, &["push", "fork", "HEAD:refs/trail/data"]);
        f.git(&local, &["update-ref", "refs/trail/data", "HEAD~"]);
        let stdout = f
            .git(
                &local,
                &["push", "--porcelain", "--force", "fork", "refs/trail/data"],
            )
            .stdout;
        let status = stdout
            .split(|&byte| byte == b'\n')
            .find(|line| line.starts_with(b"+\t"))
            .unwrap();

        assert!(matches!(
            parse_ref(status),
            Err(Error::UnexpectedPushStatus(_))
        ));
    }
}
