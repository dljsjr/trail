//! The gc guard: a ref movement is confirmed only after every `git gc` that
//! overlapped it has exited.

use std::{
    fmt::{self, Display},
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use rustix::{
    io::Errno,
    process::{Pid, test_kill_process},
};
use trail_backend_gix::{Git, Guard};
use trail_layout::DATA_REF;
use trail_object_id::ObjectId;
use trail_recovery::{Recover, Recovery};

const POLL_INTERVAL: Duration = Duration::from_millis(10);
const LIMIT: Duration = Duration::from_mins(10);
/// The age at which Git ignores a `gc.pid` (`builtin/gc.c`).
const STALE_AFTER: Duration = Duration::from_hours(12);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Backend(#[from] trail_backend_gix::Error),
    #[error(
        "Your change was lost because something else moved Git ref `{DATA_REF}` while Trail was saving it"
    )]
    Lost,
    #[error("Couldn't confirm your change")]
    StillRunning {
        path: PathBuf,
        #[source]
        source: StillRunning,
    },
    #[error("Couldn't read the `git gc` process file: {path}")]
    GcPid {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::Backend(error) => error.recovery(),
            Self::Lost | Self::StillRunning { .. } | Self::GcPid { .. } => None,
        }
    }
}

/// The `git gc` that a confirmation gave up on, as `process N on HOST`.
#[derive(Debug, thiserror::Error)]
#[error("`git gc` ({0}) was still running after 10 minutes")]
pub struct StillRunning(pub String);

/// The `git gc` that a `gc.pid` file names.
#[derive(Debug, PartialEq, Eq)]
struct Gc {
    process: Pid,
    host: String,
}

impl Gc {
    /// Parses `gc.pid` as Git writes it: `<process id> <host name>`.
    fn parse(text: &str) -> Option<Self> {
        let mut words = text.split_whitespace();
        // `Pid::from_raw` may not be given a negative number.
        let process: u32 = words.next()?.parse().ok()?;
        Some(Self {
            process: Pid::from_raw(i32::try_from(process).ok()?)?,
            host: words.next()?.to_owned(),
        })
    }

    /// A process can only be looked for on its own host, so a gc on another
    /// one counts as running.
    fn is_running(&self) -> bool {
        self.host != this_host() || test_kill_process(self.process) != Err(Errno::SRCH)
    }
}

impl Display for Gc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "process {} on {}",
            self.process.as_raw_nonzero(),
            self.host
        )
    }
}

/// Confirms that the movement of `name` to `new`, made under `guard`,
/// survived: waits for a `git gc` that overlapped it, writes back what that
/// deleted, and checks that `name` still holds `new`.
///
/// After an error the ref may have moved all the same.
pub fn confirm(
    backend: &Git,
    guard: &Guard,
    new: ObjectId,
    waiting: &dyn Fn(&dyn Display),
) -> Result<(), Error> {
    wait(&backend.gc_pid(), LIMIT, waiting)?;
    backend.read_back(guard, new)?;
    let held = match backend.tip()? {
        Some(tip) => backend.is_ancestor(new, tip)?,
        None => false,
    };
    if held { Ok(()) } else { Err(Error::Lost) }
}

/// Waits while the gc that holds `path` now still does. A gc that takes the
/// file later reads the refs after the movement, so it keeps the new objects.
fn wait(path: &Path, limit: Duration, waiting: &dyn Fn(&dyn Display)) -> Result<(), Error> {
    let Some(gc) = holder(path)? else {
        return Ok(());
    };
    waiting(&format_args!("Waiting for `git gc` to finish ({gc})"));
    let start = Instant::now();
    while holder(path)?.as_ref() == Some(&gc) {
        if start.elapsed() >= limit {
            return Err(Error::StillRunning {
                path: path.to_owned(),
                source: StillRunning(gc.to_string()),
            });
        }
        thread::sleep(POLL_INTERVAL);
    }
    Ok(())
}

/// The running gc that holds `path`, if one does. Like Git, it takes a file
/// that is too old, that it can't parse, or whose process is gone for stale.
fn holder(path: &Path) -> Result<Option<Gc>, Error> {
    match read_holder(path) {
        Ok(gc) => Ok(gc),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(Error::GcPid {
            path: path.to_owned(),
            source,
        }),
    }
}

/// The age and the text of one `gc.pid`: Git replaces the file, so both come
/// from the same open file.
fn read_holder(path: &Path) -> io::Result<Option<Gc>> {
    let mut file = File::open(path)?;
    // A time in the future has no age.
    let age = file.metadata()?.modified()?.elapsed().unwrap_or_default();
    if age > STALE_AFTER {
        return Ok(None);
    }
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok(Gc::parse(&text).filter(Gc::is_running))
}

fn this_host() -> String {
    rustix::system::uname()
        .nodename()
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, fs, time::SystemTime};

    use super::*;

    /// No process has this id: it is above every platform's limit.
    const NOBODY: u32 = 999_999_999;

    struct GcPid {
        _directory: tempfile::TempDir,
        path: PathBuf,
    }

    fn gc_pid(text: &str) -> GcPid {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("gc.pid");
        fs::write(&path, text).unwrap();
        GcPid {
            _directory: directory,
            path,
        }
    }

    fn proceeds_without_waiting(file: &GcPid) {
        wait(&file.path, LIMIT, &|notice| panic!("{notice}")).unwrap();
    }

    #[test]
    fn a_gc_whose_process_is_gone_from_this_host_is_not_waited_for() {
        proceeds_without_waiting(&gc_pid(&format!("{NOBODY} {}", this_host())));
    }

    #[test]
    fn a_gc_pid_older_than_12_hours_is_not_waited_for() {
        let file = gc_pid(&format!("{} {}", std::process::id(), this_host()));
        age(&file, Duration::from_hours(12) + Duration::from_secs(60));

        proceeds_without_waiting(&file);
    }

    #[test]
    fn a_stale_gc_pid_is_ignored_even_when_its_bytes_are_not_text() {
        let file = gc_pid("");
        fs::write(&file.path, [0xff]).unwrap();
        age(&file, STALE_AFTER + Duration::from_mins(1));

        assert!(holder(&file.path).unwrap().is_none());
    }

    fn age(file: &GcPid, by: Duration) {
        fs::File::open(&file.path)
            .unwrap()
            .set_modified(SystemTime::now() - by)
            .unwrap();
    }

    #[test]
    fn a_gc_pid_that_git_cannot_parse_is_not_waited_for() {
        let host = this_host();
        let bad_ids = ["x", "0", "-1", "4294967295"].map(|id| format!("{id} {host}"));
        for text in ["", "123"]
            .into_iter()
            .chain(bad_ids.iter().map(String::as_str))
        {
            proceeds_without_waiting(&gc_pid(text));
        }
    }

    /// Waits on `file`, removing it when the wait is announced, and returns
    /// the announcements.
    fn wait_until_removed(file: &GcPid) -> Vec<String> {
        let notices = RefCell::new(Vec::new());
        wait(&file.path, LIMIT, &|notice| {
            notices.borrow_mut().push(notice.to_string());
            fs::remove_file(&file.path).unwrap();
        })
        .unwrap();
        notices.into_inner()
    }

    #[test]
    fn a_gc_on_another_host_is_waited_for() {
        let notices = wait_until_removed(&gc_pid(&format!("{NOBODY} elsewhere")));

        assert_eq!(
            notices,
            [format!(
                "Waiting for `git gc` to finish (process {NOBODY} on elsewhere)"
            )]
        );
    }

    #[test]
    fn a_running_gc_that_belongs_to_another_user_is_waited_for() {
        // Process 1 belongs to root, so this test may not signal it.
        let notices = wait_until_removed(&gc_pid(&format!("1 {}", this_host())));

        assert_eq!(notices.len(), 1);
    }

    #[test]
    fn a_gc_that_outlasts_the_limit_is_an_error_that_names_it() {
        let file = gc_pid(&format!("1 {}", this_host()));

        let error = wait(&file.path, Duration::from_millis(30), &|_| {}).unwrap_err();

        assert!(
            matches!(error, Error::StillRunning { ref path, .. } if *path == file.path),
            "{error:?}"
        );
    }

    #[test]
    fn the_wait_gives_up_after_10_minutes_and_says_so() {
        assert_eq!(LIMIT, Duration::from_mins(10));
        let error = Error::StillRunning {
            path: PathBuf::from("/x/.git/gc.pid"),
            source: StillRunning(Gc::parse("123 sonny").unwrap().to_string()),
        };

        assert_eq!(error.to_string(), "Couldn't confirm your change");
        assert_eq!(
            std::error::Error::source(&error).unwrap().to_string(),
            "`git gc` (process 123 on sonny) was still running after 10 minutes"
        );
    }

    #[test]
    fn the_wait_ends_when_another_gc_takes_the_file() {
        // The new gc reads the refs after the movement, so it isn't waited for.
        let file = gc_pid(&format!("1 {}", this_host()));

        wait(&file.path, Duration::from_secs(5), &|_| {
            fs::write(&file.path, "1 elsewhere").unwrap();
        })
        .unwrap();
    }

    #[test]
    fn a_gc_pid_that_cannot_be_read_is_an_error() {
        let file = gc_pid("");
        fs::remove_file(&file.path).unwrap();
        fs::create_dir(&file.path).unwrap();

        let error = wait(&file.path, LIMIT, &|_| {}).unwrap_err();

        assert_eq!(
            error.to_string(),
            format!(
                "Couldn't read the `git gc` process file: {}",
                file.path.display()
            )
        );
    }

    #[test]
    fn a_failed_confirmation_has_the_class_of_the_backend_error_behind_it() {
        let bug = Error::from(trail_backend_gix::Error::Mode(0o100755));
        let lost = Error::Lost;

        assert_eq!(bug.recovery(), Some(Recovery::Bug));
        assert_eq!(lost.recovery(), None);
    }
}
