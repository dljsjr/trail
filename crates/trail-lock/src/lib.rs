use std::{
    fmt,
    fs::{File, TryLockError},
    io,
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
    process, thread,
    time::{Duration, Instant},
};

const POLL_INTERVAL: Duration = Duration::from_millis(10);
const HOSTNAME_CAPACITY: usize = 256;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Timed out waiting for the Trail lock at {path}. Run the command again.")]
    Busy { path: PathBuf },
    #[error("Cannot acquire the Trail lock at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

pub struct Lock {
    warning_after: Duration,
    timeout: Duration,
}

#[derive(Debug)]
pub struct Guard {
    _file: File,
}

pub struct Waiting<'a> {
    path: &'a Path,
    holder: &'a str,
}

impl fmt::Display for Waiting<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Waiting for the Trail lock at {}", self.path.display())?;
        if !self.holder.is_empty() {
            write!(f, " (holder: {})", self.holder)?;
        }
        Ok(())
    }
}

impl Default for Lock {
    fn default() -> Self {
        Self::new(Duration::from_secs(1), Duration::from_mins(10))
    }
}

impl Lock {
    pub fn new(warning_after: Duration, timeout: Duration) -> Self {
        Self {
            warning_after,
            timeout,
        }
    }

    /// The parent directory must exist. The file stays on disk so all contenders lock the same inode.
    pub fn acquire(&self, path: &Path, waiting: impl FnOnce(Waiting<'_>)) -> Result<Guard, Error> {
        let wrap_io = |source| Error::Io {
            path: path.to_owned(),
            source,
        };
        let file = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)
            .map_err(wrap_io)?;
        if !self.wait_for_flock(&file, path, waiting).map_err(wrap_io)? {
            return Err(Error::Busy {
                path: path.to_owned(),
            });
        }
        let host = rustix::system::uname();
        let metadata = format!("{} {}\n", process::id(), host.nodename().to_string_lossy());
        file.write_all_at(metadata.as_bytes(), 0).map_err(wrap_io)?;
        file.set_len(metadata.len() as u64).map_err(wrap_io)?;
        Ok(Guard { _file: file })
    }

    fn wait_for_flock(
        &self,
        file: &File,
        path: &Path,
        waiting: impl FnOnce(Waiting<'_>),
    ) -> io::Result<bool> {
        let start = Instant::now();
        let mut attempt = file.try_lock();
        let mut waiting = Some(waiting);
        while let Err(TryLockError::WouldBlock) = attempt {
            let elapsed = start.elapsed();
            let mut sleep = POLL_INTERVAL.min(self.timeout.saturating_sub(elapsed));
            if waiting.is_some() {
                let until_warning = self.warning_after.saturating_sub(elapsed);
                sleep = sleep.min(until_warning);
                if until_warning.is_zero() && elapsed < self.timeout {
                    report_wait(file, path, waiting.take().unwrap())?;
                }
            }
            if !sleep.is_zero() {
                thread::sleep(sleep);
            }
            if start.elapsed() >= self.timeout {
                return Ok(false);
            }
            attempt = file.try_lock();
        }
        attempt?;
        Ok(true)
    }
}

fn report_wait(file: &File, path: &Path, waiting: impl FnOnce(Waiting<'_>)) -> io::Result<()> {
    let mut bytes = [0; HOSTNAME_CAPACITY + 12];
    let length = file.read_at(&mut bytes, 0)?;
    let record = String::from_utf8_lossy(&bytes[..length]);
    let holder = record.lines().next().unwrap_or_default();
    waiting(Waiting { path, holder });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_lock_timing_warns_after_one_second_and_times_out_after_ten_minutes() {
        let lock = Lock::default();

        assert_eq!(lock.warning_after, Duration::from_secs(1));
        assert_eq!(lock.timeout, Duration::from_mins(10));
    }
}
