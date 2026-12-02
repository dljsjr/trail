//! The gc guard (SDD 8.3): a ref movement is confirmed only after every
//! `git gc` that overlapped it has exited.

use std::{
    error::Error as StdError,
    fmt::{self, Display},
    fs, io,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use trail_backend::Backend;

const POLL_INTERVAL: Duration = Duration::from_millis(10);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Backend(Box<dyn StdError + Send + Sync>),
    #[error("Couldn't read the `git gc` process file: {path}")]
    GcPid {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// The `git gc` that a `gc.pid` file names.
#[derive(PartialEq, Eq)]
struct Gc {
    process: String,
    host: String,
}

impl Display for Gc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "process {} on {}", self.process, self.host)
    }
}

/// Confirms that the ref movement to `new`, made under `guard`, survived.
pub fn confirm<B: Backend>(
    backend: &B,
    guard: &B::Guard<'_>,
    new: B::Id,
    waiting: &dyn Fn(&dyn Display),
) -> Result<(), Error> {
    if let Some(path) = backend.gc_pid() {
        wait(&path, waiting)?;
    }
    backend
        .read_back(guard, new)
        .map_err(|source| Error::Backend(Box::new(source)))
}

/// Waits while the gc that holds `path` now still does. A gc that takes the
/// file later reads the refs after the movement, so it keeps the new objects.
fn wait(path: &Path, waiting: &dyn Fn(&dyn Display)) -> Result<(), Error> {
    let Some(gc) = holder(path)? else {
        return Ok(());
    };
    waiting(&format_args!("Waiting for `git gc` to finish ({gc})"));
    while holder(path)?.as_ref() == Some(&gc) {
        thread::sleep(POLL_INTERVAL);
    }
    Ok(())
}

fn holder(path: &Path) -> Result<Option<Gc>, Error> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(Error::GcPid {
                path: path.to_owned(),
                source,
            });
        }
    };
    Ok(text.split_once(' ').map(|(process, host)| Gc {
        process: process.to_owned(),
        host: host.to_owned(),
    }))
}
