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
    Refused {
        kind: Rejection,
        reason: String,
        /// The failing endpoint of a remote that pushes to several URLs.
        destination: Option<String>,
    },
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
    let statuses = parse_statuses(&output.stdout)?;
    let multiple = statuses.len() > 1;
    let mut status = None;
    for (url, mut at_url) in statuses {
        match &mut at_url {
            PushStatus::Refused { destination, .. } => {
                *destination = multiple.then(|| String::from_utf8_lossy(url).into_owned());
                status = Some(at_url);
                break;
            }
            PushStatus::Updated => status = Some(at_url),
            PushStatus::UpToDate => {
                status.get_or_insert(at_url);
            }
        }
    }
    // Git exits 1 for ref refusals. A later connection can still fail fatally
    // after an earlier URL reported a refusal.
    match status {
        Some(status)
            if output.status.success()
                || (output.status.code() == Some(1)
                    && matches!(status, PushStatus::Refused { .. })) =>
        {
            Ok(PushReport {
                status,
                stderr: output.stderr,
            })
        }
        None if output.status.success() => Err(Error::MissingPushStatus),
        _ => Err(Error::PushFailed {
            remote: name.clone(),
            source: output.into(),
        }),
    }
}

fn parse_statuses(stdout: &[u8]) -> Result<Vec<(&[u8], PushStatus)>, Error> {
    let mut lines = stdout.split(|&byte| byte == b'\n');
    let mut statuses = Vec::new();
    while let Some(line) = lines.next() {
        if let Some(url) = line.strip_prefix(b"To ") {
            let line = lines.next().unwrap_or_default();
            let status =
                parse_ref(line)?.ok_or_else(|| Error::UnexpectedPushStatus(line.to_vec()))?;
            statuses.push((url, status));
        } else if parse_ref(line)?.is_some() {
            return Err(Error::UnexpectedPushStatus(line.to_vec()));
        }
    }
    Ok(statuses)
}

fn parse_ref(line: &[u8]) -> Result<Option<PushStatus>, Error> {
    let [flag, b'\t', fields @ ..] = line else {
        return Ok(None);
    };
    let unexpected = || Error::UnexpectedPushStatus(line.to_vec());
    let summary = fields
        .strip_prefix(DATA_REF.as_bytes())
        .and_then(|fields| fields.strip_prefix(b":"))
        .and_then(|fields| fields.strip_prefix(DATA_REF.as_bytes()))
        .and_then(|fields| fields.strip_prefix(b"\t"))
        .ok_or_else(unexpected)?;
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
                destination: None,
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
