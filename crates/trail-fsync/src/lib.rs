use std::{
    fs::File,
    io,
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    str::FromStr,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Durability {
    #[default]
    Full,
    Ordered,
    Off,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(
        "Git setting `trail.durability` must be `full`, `ordered`, or `off`, not `{}`",
        .0.escape_debug()
    )]
    InvalidDurability(String),
    #[error("Cannot confirm the file is on disk: {path}")]
    Sync {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

impl FromStr for Durability {
    type Err = Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "full" => Ok(Self::Full),
            "ordered" => Ok(Self::Ordered),
            "off" => Ok(Self::Off),
            _ => Err(Error::InvalidDurability(value.to_owned())),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Method {
    Fsync,
    #[cfg(target_os = "linux")]
    SyncFileRange,
    #[cfg(target_os = "macos")]
    FullFsync,
    #[cfg(target_os = "macos")]
    BarrierFsync,
}

impl Method {
    #[cfg(target_os = "linux")]
    const FULL: Self = Self::Fsync;
    #[cfg(target_os = "macos")]
    const FULL: Self = Self::FullFsync;
    #[cfg(target_os = "linux")]
    const ORDERED: Self = Self::Fsync;
    #[cfg(target_os = "macos")]
    const ORDERED: Self = Self::BarrierFsync;

    fn sync(self, file: &File) -> io::Result<()> {
        let fd = file.as_raw_fd();
        // SAFETY: the file owns the descriptor for the duration of the call.
        let result = unsafe {
            match self {
                Self::Fsync => libc::fsync(fd),
                #[cfg(target_os = "linux")]
                Self::SyncFileRange => libc::sync_file_range(
                    fd,
                    0,
                    0,
                    libc::SYNC_FILE_RANGE_WAIT_BEFORE
                        | libc::SYNC_FILE_RANGE_WRITE
                        | libc::SYNC_FILE_RANGE_WAIT_AFTER,
                ),
                #[cfg(target_os = "macos")]
                Self::FullFsync => libc::fcntl(fd, libc::F_FULLFSYNC),
                #[cfg(target_os = "macos")]
                Self::BarrierFsync => libc::fcntl(fd, libc::F_BARRIERFSYNC),
            }
        };
        if result == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event<'a> {
    Sync { path: &'a Path, method: Method },
    Renamed { destination: &'a Path },
}

pub struct Syncer<'a> {
    durability: Durability,
    observer: Option<&'a dyn Fn(Event<'_>)>,
}

impl<'a> Syncer<'a> {
    pub fn new(durability: Durability) -> Self {
        Self {
            durability,
            observer: None,
        }
    }

    pub fn with_observer(mut self, observer: &'a dyn Fn(Event<'_>)) -> Self {
        self.observer = Some(observer);
        self
    }

    pub fn write_out_file(&self, path: &Path) -> Result<(), Error> {
        #[cfg(target_os = "linux")]
        let method = Method::SyncFileRange;
        #[cfg(target_os = "macos")]
        let method = Method::Fsync;
        self.sync(path, method)
    }

    pub fn write_out_directory(&self, path: &Path) -> Result<(), Error> {
        self.sync(path, Method::Fsync)
    }

    pub fn flush(&self, path: &Path) -> Result<(), Error> {
        let method = if self.durability == Durability::Ordered {
            Method::ORDERED
        } else {
            Method::FULL
        };
        self.sync(path, method)
    }

    /// Record the rename performed by an opaque operation, such as a gix ref commit.
    pub fn rename<T, E>(
        &self,
        destination: &Path,
        operation: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let result = operation()?;
        self.observe(Event::Renamed { destination });
        Ok(result)
    }

    fn sync(&self, path: &Path, method: Method) -> Result<(), Error> {
        if self.durability == Durability::Off {
            return Ok(());
        }
        File::open(path)
            .and_then(|file| method.sync(&file))
            .map_err(|source| Error::Sync {
                path: path.to_owned(),
                source,
            })?;
        self.observe(Event::Sync { path, method });
        Ok(())
    }

    fn observe(&self, event: Event<'_>) {
        if let Some(observe) = self.observer {
            observe(event);
        }
    }
}
