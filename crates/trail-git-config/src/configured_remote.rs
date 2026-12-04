use std::path::{Path, PathBuf};

use gix::{bstr::ByteSlice, refspec::RefSpec};
use trail_layout::{DATA_REF, RemoteName};

use crate::Error;

#[derive(Debug)]
pub struct ConfiguredRemote {
    git_dir: PathBuf,
    working_dir: PathBuf,
    name: RemoteName,
    fetch_refspecs: Vec<RefSpec>,
}

impl ConfiguredRemote {
    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }

    pub fn working_dir(&self) -> &Path {
        &self.working_dir
    }

    pub fn name(&self) -> &RemoteName {
        &self.name
    }

    pub fn check_push_tracking(&self) -> Result<(), Error> {
        let prefix = self.name.tracking_prefix();
        for spec in &self.fetch_refspecs {
            let spec = spec.to_ref();
            if let (Some(source), Some(destination)) = (spec.source(), spec.destination())
                && sources_data_ref(source)
                && !destination.starts_with(prefix.as_bytes())
            {
                return Err(Error::PushTrackingRefspec {
                    remote: self.name.clone(),
                    prefix,
                    refspec: spec.to_bstring().to_string(),
                });
            }
        }
        Ok(())
    }
}

/// Read the named remote and its fetch refspecs from this repository's Git configuration.
/// A refspec the parser cannot read is an error, not a mapping to skip.
pub(crate) fn remote(
    git: &gix::Repository,
    working_dir: &Path,
    name: &RemoteName,
) -> Result<ConfiguredRemote, Error> {
    let config = git.config_snapshot();
    if config
        .string(format!("remote.{name}.url").as_str())
        .is_none_or(|url| url.is_empty())
    {
        return Err(Error::UnconfiguredRemote(name.clone()));
    }
    let fetch_refspecs = config
        .plumbing()
        .strings(format!("remote.{name}.fetch").as_str())
        .into_iter()
        .flatten()
        .map(|value| {
            gix::refspec::parse(value.as_bstr(), gix::refspec::parse::Operation::Fetch)
                .map(Into::into)
                .map_err(|source| Error::FetchRefspec {
                    remote: name.clone(),
                    refspec: value.to_string(),
                    source,
                })
        })
        .collect::<Result<_, _>>()?;
    Ok(ConfiguredRemote {
        git_dir: git.git_dir().to_owned(),
        working_dir: working_dir.to_owned(),
        name: name.clone(),
        fetch_refspecs,
    })
}

fn sources_data_ref(source: &[u8]) -> bool {
    let reference = DATA_REF.as_bytes();
    match source.find_byte(b'*') {
        Some(star) => reference
            .strip_prefix(&source[..star])
            .is_some_and(|rest| rest.ends_with(&source[star + 1..])),
        None => source == reference,
    }
}
