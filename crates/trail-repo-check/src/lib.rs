// SPDX-License-Identifier: AGPL-3.0-only

use std::path::PathBuf;

use trail_discover::Location;

#[derive(Debug)]
pub struct Checked(Location);

impl Checked {
    pub fn location(&self) -> &Location {
        &self.0
    }
}

/// An environment error: Trail cannot use this Git repository.
#[derive(Debug, thiserror::Error)]
pub enum Refusal {
    #[error(
        "The repository at {0} stores its refs in the reftable format. Trail supports only the files format. Convert it with `git refs migrate --ref-format=files`."
    )]
    Reftable(PathBuf),
    #[error("The repository at {path} uses the {format} object format. Trail supports only SHA-1.")]
    ObjectFormat { path: PathBuf, format: String },
    #[error("Trail cannot read this Git configuration file: {path}")]
    Config {
        path: PathBuf,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
}

pub fn check(location: Location) -> Result<Checked, Refusal> {
    let path = location.common_dir().join("config");
    // Inspect the format before gix tries to interpret the object store or refs.
    let config = gix::config::File::from_path_no_includes(path.clone(), gix::config::Source::Local)
        .map_err(|source| Refusal::Config {
            path,
            source: Box::new(source),
        })?;
    if config
        .string("extensions.refStorage")
        .is_some_and(|value| value.eq_ignore_ascii_case(b"reftable"))
    {
        return Err(Refusal::Reftable(location.common_dir().to_owned()));
    }
    if let Some(format) = config.string("extensions.objectFormat")
        && format.as_slice() != b"sha1"
    {
        return Err(Refusal::ObjectFormat {
            path: location.common_dir().to_owned(),
            format: format.to_string(),
        });
    }
    Ok(Checked(location))
}
