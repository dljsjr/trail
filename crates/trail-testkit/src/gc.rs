// SPDX-License-Identifier: AGPL-3.0-only

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

use crate::Fixture;

/// How long a gc may take to reach the hold, and to exit once released. The
/// hold also ends by itself after this long.
const LIMIT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(5);

/// A blob whose id starts with `00`, the first directory that prune scans, so
/// that prune walks the refs before it scans any other directory.
const FIRST_SCANNED: &str = "junk 112\n";

/// A `git gc --prune=now` held right after prune walked what the refs reach.
/// When it resumes, it deletes the loose objects that no ref reached then,
/// those of any later write included.
///
/// The hold is `gc.recentObjectsHook`, which prune runs between its walk and
/// its deletions. It needs Git 2.42 or newer, and was checked with 2.56.1.
pub struct FrozenGc {
    gc: Child,
    release: PathBuf,
}

impl Fixture {
    pub fn frozen_gc(&self, repo: &Path) -> FrozenGc {
        let junk = self.root().join("junk");
        fs::write(&junk, FIRST_SCANNED).unwrap();
        let id = self.git(repo, &["hash-object", "-w", junk.to_str().unwrap()]);
        assert!(id.stdout.starts_with(b"00"));
        let walked = self.root().join("gc-walked");
        let release = self.root().join("gc-release");
        // Prune runs this hook once, after its walk.
        let hook = format!(
            ": > '{}'; n=0; while [ ! -e '{}' ] && [ $n -lt {} ]; do sleep 0.05; n=$((n+1)); done",
            walked.display(),
            release.display(),
            LIMIT.as_millis() / 50,
        );
        self.git(repo, &["config", "gc.recentObjectsHook", &hook]);
        let gc = self
            .command("git", repo)
            .args(["gc", "--quiet", "--prune=now"])
            .spawn()
            .unwrap();
        let mut frozen = FrozenGc { gc, release };
        within_limit("`git gc` never ran the hook", || {
            assert_eq!(
                frozen.gc.try_wait().unwrap(),
                None,
                "`git gc` exited without holding in `gc.recentObjectsHook`, which needs Git 2.42 or newer"
            );
            walked.exists()
        });
        frozen
    }
}

impl FrozenGc {
    pub fn pid(&self) -> u32 {
        self.gc.id()
    }

    pub fn release(&self) {
        fs::write(&self.release, "").unwrap();
    }

    /// Releases the gc and waits until it exits successfully.
    pub fn finish(mut self) {
        self.release();
        within_limit("`git gc` didn't exit", || {
            self.gc.try_wait().unwrap().is_some()
        });
        assert!(self.gc.wait().unwrap().success(), "`git gc` failed");
    }
}

impl Drop for FrozenGc {
    fn drop(&mut self) {
        // A failing test must not leave a gc, or the shell of its hook, running
        // in a directory that is about to be deleted.
        let _ = fs::write(&self.release, "");
        let start = Instant::now();
        while matches!(self.gc.try_wait(), Ok(None)) {
            if start.elapsed() >= LIMIT {
                let _ = self.gc.kill();
                let _ = self.gc.wait();
                return;
            }
            thread::sleep(POLL);
        }
    }
}

fn within_limit(failure: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < LIMIT, "{failure} within {LIMIT:?}");
        thread::sleep(POLL);
    }
}
