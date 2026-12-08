use std::{
    borrow::Cow,
    env,
    ffi::OsString,
    io,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{self, Path, PathBuf},
    process::{Command, ExitStatus},
};

#[derive(Debug, thiserror::Error)]
pub enum SelectError {
    #[error("No editor is set")]
    NotConfigured,
    #[error("Couldn't read the editor command in `{variable}`")]
    InvalidCommand { variable: &'static str },
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Couldn't start the editor")]
    Start(#[source] io::Error),
    #[error("The editor returned {0}")]
    Exited(ExitStatus),
}

pub struct Editor {
    program: PathBuf,
    args: Vec<OsString>,
}

impl Editor {
    pub fn select(explicit: Option<PathBuf>) -> Result<Self, SelectError> {
        if let Some(program) = explicit {
            return Ok(Self {
                program,
                args: Vec::new(),
            });
        }
        let (variable, value) = ["VISUAL", "EDITOR"]
            .into_iter()
            .find_map(|variable| {
                env::var_os(variable)
                    .filter(|value| !value.is_empty())
                    .map(|value| (variable, value))
            })
            .ok_or(SelectError::NotConfigured)?;
        let invalid = || SelectError::InvalidCommand { variable };
        let mut words = shlex::bytes::split(value.as_bytes())
            .ok_or_else(invalid)?
            .into_iter()
            .map(OsString::from_vec);
        let program = words
            .next()
            .filter(|word| !word.is_empty())
            .ok_or_else(invalid)?;
        Ok(Self {
            program: program.into(),
            args: words.collect(),
        })
    }

    pub fn run(&self, directory: &Path, draft: &Path) -> Result<(), Error> {
        let program = if self.program.is_relative()
            && self
                .program
                .parent()
                .is_some_and(|p| !p.as_os_str().is_empty())
        {
            Cow::Owned(
                path::absolute(directory)
                    .map_err(Error::Start)?
                    .join(&self.program),
            )
        } else {
            Cow::Borrowed(self.program.as_path())
        };
        let status = Command::new(program.as_ref())
            .current_dir(directory)
            .args(&self.args)
            .arg(draft)
            .stdout(io::stderr())
            .status()
            .map_err(Error::Start)?;
        if status.success() {
            Ok(())
        } else {
            Err(Error::Exited(status))
        }
    }
}
