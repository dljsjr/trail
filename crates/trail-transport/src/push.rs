use std::{path::Path, process::Command};

use trail_config::PushPermit;
use trail_git_config::ConfiguredRemote;
use trail_layout::{RemoteName, STORE_REF_PREFIX};

use crate::{Error, git_command};

#[derive(Debug, PartialEq, Eq)]
pub struct PushReport {
    pub refs: Vec<PushRef>,
    pub stderr: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PushRef {
    Updated(Vec<u8>),
    UpToDate(Vec<u8>),
    Refused {
        name: Vec<u8>,
        kind: Rejection,
        reason: String,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum Rejection {
    RemoteMoved,
    Other,
}

/// Push the local Trail refs without force after comparing the config with
/// the remote (storage spec §10.3). Ref refusals are reported in `PushReport`,
/// along with any refs Git accepted.
pub fn push(remote: &ConfiguredRemote<'_>, permit: PushPermit) -> Result<PushReport, Error> {
    let name = remote.name();
    if permit.remote() != name {
        return Err(Error::PushPermitMismatch {
            remote: name.clone(),
            compared: permit.remote().clone(),
        });
    }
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
    let refs: Vec<_> = output
        .stdout
        .split(|byte| *byte == b'\n')
        .filter_map(|line| parse_ref(line).transpose())
        .collect::<Result<_, _>>()?;
    if !output.status.success()
        && !refs
            .iter()
            .any(|result| matches!(result, PushRef::Refused { .. }))
    {
        return Err(Error::PushFailed {
            remote: name.clone(),
            source: output.into(),
        });
    }
    Ok(PushReport {
        refs,
        stderr: output.stderr,
    })
}

fn parse_ref(line: &[u8]) -> Result<Option<PushRef>, Error> {
    let [flag, b'\t', fields @ ..] = line else {
        return Ok(None);
    };
    let unexpected = || Error::UnexpectedPushStatus(line.to_vec());
    let mut fields = fields.splitn(2, |&byte| byte == b'\t');
    let pair = fields.next().unwrap();
    let summary = fields.next().ok_or_else(unexpected)?;
    let mut names = pair.splitn(2, |&byte| byte == b':');
    let from = names.next().unwrap();
    let to = names.next().ok_or_else(unexpected)?;
    if from != to || !to.starts_with(STORE_REF_PREFIX.as_bytes()) {
        return Err(unexpected());
    }
    let name = to.to_vec();
    let status = match flag {
        b'=' => PushRef::UpToDate(name),
        b' ' | b'*' => PushRef::Updated(name),
        b'!' => {
            let kind = match summary {
                b"[rejected] (non-fast-forward)" | b"[rejected] (fetch first)" => {
                    Rejection::RemoteMoved
                }
                _ => Rejection::Other,
            };
            PushRef::Refused {
                name,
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
        .arg(format!("{STORE_REF_PREFIX}*:{STORE_REF_PREFIX}*"));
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
        f.git(&local, &["push", "fork", "HEAD:refs/trail/tasks"]);
        f.git(&local, &["update-ref", "refs/trail/tasks", "HEAD~"]);
        let stdout = f
            .git(
                &local,
                &["push", "--porcelain", "--force", "fork", "refs/trail/tasks"],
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
