use std::{
    collections::BTreeSet,
    fs,
    io::{self, ErrorKind},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use clap::{Args, Subcommand, ValueEnum};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use serde::{Deserialize, Serialize};
use trail_output::Format;

const SKILL: &str = include_str!("../../../skills/trail/SKILL.md");
const RECORD: &str = ".trail-skill.json";
const RECORD_VERSION: u8 = 1;

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Install the skill where agents can find it
    Install(InstallArgs),
}

#[derive(Debug, Args)]
pub struct InstallArgs {
    /// Install in the home directory instead of the current directory
    #[arg(short, long)]
    global: bool,
    /// Skill directory layout. Repeat for more agents
    #[arg(long = "agent", value_enum, default_value = "agents")]
    agents: Vec<Agent>,
    /// Replace a modified skill file
    #[arg(long)]
    force: bool,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, ValueEnum)]
enum Agent {
    Agents,
    ClaudeCode,
}

impl Agent {
    fn directory(self) -> &'static str {
        match self {
            Self::Agents => ".agents/skills/trail",
            Self::ClaudeCode => ".claude/skills/trail",
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Set HOME to an absolute path to install the skill globally")]
    Home,
    #[error("Couldn't resolve the install directory `{path}`")]
    Directory {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("Couldn't read `{path}`")]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("Refusing to install through a symlink or unexpected file type: `{0}`")]
    UnsafePath(PathBuf),
    #[error("Refusing to replace a modified or unmanaged skill at `{0}`")]
    Modified(PathBuf),
    #[error("The skill changed before it could be installed: `{0}`")]
    Changed(PathBuf),
    #[error("Couldn't save a copy while replacing `{path}`")]
    SavePrevious {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error(
        "Couldn't restore `{path}` after a file type changed; the previous entry is at `{saved}`"
    )]
    Restore {
        path: PathBuf,
        saved: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error(transparent)]
    Write(#[from] trail_atomic_write::Error),
    #[error("Couldn't write the skill result as JSON")]
    Json(#[from] serde_json::Error),
}

pub fn run(directory: &Path, format: Format, command: Option<Command>) -> Result<String, Error> {
    match command {
        None => match format {
            Format::Text => Ok(SKILL.strip_suffix('\n').unwrap_or(SKILL).to_owned()),
            Format::Json => Ok(serde_json::to_string(SKILL)?),
        },
        Some(Command::Install(args)) => install(directory, format, args),
    }
}

fn install(directory: &Path, format: Format, args: InstallArgs) -> Result<String, Error> {
    let base = if args.global {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or(Error::Home)?
    } else {
        std::path::absolute(directory).map_err(|source| Error::Directory {
            path: directory.to_owned(),
            source,
        })?
    };
    let expected_record = serde_json::to_vec(&InstallRecord {
        version: RECORD_VERSION,
        hash: hash(SKILL.as_bytes()),
    })?;
    let force = args.force;
    let installations = args
        .agents
        .into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|agent| Installation::plan(base.join(agent.directory()), &expected_record, force))
        .collect::<Result<Vec<_>, Error>>()?;
    let report = Report { installations };
    let output = match format {
        Format::Text => report
            .installations
            .iter()
            .map(|item| format!("{}: {}", item.destination.display(), item.outcome.label()))
            .collect::<Vec<_>>()
            .join("\n"),
        Format::Json => serde_json::to_string(&report)?,
    };
    for item in report.installations {
        item.apply(&expected_record)?;
    }
    Ok(output)
}

#[derive(Serialize)]
struct Report {
    installations: Vec<Installation>,
}

#[derive(Serialize)]
struct Installation {
    destination: PathBuf,
    outcome: Outcome,
    #[serde(skip)]
    previous: SkillFiles,
    #[serde(skip)]
    skill: Put,
    #[serde(skip)]
    record: Put,
}

#[derive(Eq, PartialEq)]
struct SkillFiles {
    skill: Option<Vec<u8>>,
    record: Option<Vec<u8>>,
}

impl SkillFiles {
    fn read(destination: &Path) -> Result<Self, Error> {
        if metadata(destination)?.is_some_and(|entry| !entry.is_dir()) {
            return Err(Error::UnsafePath(destination.to_owned()));
        }
        Ok(Self {
            skill: read_file(&destination.join("SKILL.md"))?,
            record: read_file(&destination.join(RECORD))?,
        })
    }

    fn checkout_is_unchanged(&self) -> bool {
        self.skill
            .as_deref()
            .zip(self.record.as_deref())
            .is_some_and(|(skill, record)| {
                serde_json::from_slice::<InstallRecord>(record).is_ok_and(|record| {
                    record.version == RECORD_VERSION && record.hash == hash(skill)
                })
            })
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct InstallRecord {
    version: u8,
    hash: String,
}

fn hash(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Installed,
    Unchanged,
    Updated,
    Replaced,
}

impl Outcome {
    fn label(&self) -> &'static str {
        match self {
            Self::Installed => "installed",
            Self::Unchanged => "unchanged",
            Self::Updated => "updated",
            Self::Replaced => "replaced",
        }
    }
}

#[derive(Clone, Copy)]
enum Put {
    Keep,
    Create,
    Replace,
}

impl Put {
    fn plan(before: Option<&[u8]>, after: &[u8]) -> Self {
        match before {
            Some(bytes) if bytes == after => Self::Keep,
            Some(_) => Self::Replace,
            None => Self::Create,
        }
    }
}

impl Installation {
    fn plan(destination: PathBuf, expected_record: &[u8], force: bool) -> Result<Self, Error> {
        let previous = SkillFiles::read(&destination)?;
        let skill = Put::plan(previous.skill.as_deref(), SKILL.as_bytes());
        let record = Put::plan(previous.record.as_deref(), expected_record);
        let outcome = match (skill, record) {
            (Put::Keep, Put::Keep) => Outcome::Unchanged,
            (Put::Create, Put::Create) => Outcome::Installed,
            (Put::Keep, _) => Outcome::Updated,
            _ if previous.checkout_is_unchanged() => Outcome::Updated,
            _ if force => Outcome::Replaced,
            _ => return Err(Error::Modified(destination.join("SKILL.md"))),
        };
        Ok(Self {
            destination,
            outcome,
            previous,
            skill,
            record,
        })
    }

    fn apply(self, expected_record: &[u8]) -> Result<(), Error> {
        if matches!(self.outcome, Outcome::Unchanged) {
            return Ok(());
        }
        if SkillFiles::read(&self.destination)? != self.previous {
            return Err(Error::Changed(self.destination));
        }
        put_file(&self.destination, "SKILL.md", self.skill, SKILL.as_bytes())?;
        put_file(&self.destination, RECORD, self.record, expected_record)
    }
}

fn put_file(directory: &Path, name: &str, action: Put, after: &[u8]) -> Result<(), Error> {
    let path = directory.join(name);
    match action {
        Put::Keep => {}
        Put::Create => trail_atomic_write::create(directory, name, after)?,
        Put::Replace => {
            let save_error = |source| Error::SavePrevious {
                path: path.clone(),
                source,
            };
            let previous = tempfile::Builder::new()
                .prefix(".trail-skill-previous-")
                .permissions(fs::Permissions::from_mode(0o700))
                .tempdir_in(directory)
                .map_err(save_error)?;
            let saved_name = format!("{name}.previous");
            let staged = previous.path().join(&saved_name);
            trail_atomic_write::create(previous.path(), &saved_name, after)?;
            // An editor can save after the preflight. Keep the entry actually displaced by the swap.
            renameat_with(CWD, &staged, CWD, &path, RenameFlags::EXCHANGE)
                .map_err(|error| save_error(error.into()))?;
            let _ = previous.keep();
            if !fs::symlink_metadata(&staged)
                .map_err(|source| read_error(&staged, source))?
                .is_file()
            {
                renameat_with(CWD, &staged, CWD, &path, RenameFlags::EXCHANGE).map_err(
                    |source| Error::Restore {
                        path: path.clone(),
                        saved: staged,
                        source: source.into(),
                    },
                )?;
                return Err(Error::UnsafePath(path));
            }
        }
    }
    Ok(())
}

fn read_file(path: &Path) -> Result<Option<Vec<u8>>, Error> {
    match metadata(path)? {
        None => Ok(None),
        Some(entry) if entry.is_file() => fs::read(path)
            .map(Some)
            .map_err(|source| read_error(path, source)),
        Some(_) => Err(Error::UnsafePath(path.to_owned())),
    }
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>, Error> {
    match fs::symlink_metadata(path) {
        Ok(entry) => Ok(Some(entry)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(source) => Err(read_error(path, source)),
    }
}

fn read_error(path: &Path, source: io::Error) -> Error {
    Error::Read {
        path: path.to_owned(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::MetadataExt;

    use super::*;

    #[test]
    fn updating_a_file_keeps_the_bytes_written_after_it_was_checked() {
        let temporary = tempfile::tempdir().unwrap();
        let directory = temporary.path();
        let name = "SKILL.md";
        let path = directory.join(name);
        fs::write(&path, b"a late edit").unwrap();
        let inode = fs::metadata(&path).unwrap().ino();

        put_file(directory, name, Put::Replace, b"new skill").unwrap();

        assert_eq!(fs::read(directory.join(name)).unwrap(), b"new skill");
        let backup = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.is_dir())
            .unwrap();
        assert_eq!(fs::metadata(&backup).unwrap().mode() & 0o077, 0);
        let displaced = backup.join("SKILL.md.previous");
        assert_eq!(fs::metadata(&displaced).unwrap().ino(), inode);
        assert_eq!(fs::read(&displaced).unwrap(), b"a late edit");
    }

    #[test]
    fn a_directory_that_appears_after_preflight_is_restored_and_refused() {
        let temporary = tempfile::tempdir().unwrap();
        let directory = temporary.path();
        let name = "SKILL.md";
        let path = directory.join(name);
        fs::create_dir(&path).unwrap();
        fs::write(path.join("untouched"), b"keep this").unwrap();

        let outcome = put_file(directory, name, Put::Replace, b"new skill");

        assert!(matches!(outcome, Err(Error::UnsafePath(path)) if path == directory.join(name)));
        assert_eq!(fs::read(path.join("untouched")).unwrap(), b"keep this");
    }
}
