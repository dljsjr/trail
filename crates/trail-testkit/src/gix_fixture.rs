use std::path::Path;

use trail_backend_gix::Git;
use trail_fsync::Durability;
use trail_repo_check::Checked;

pub struct GixFixture {
    _directory: tempfile::TempDir,
    checked: Checked,
}

impl Default for GixFixture {
    fn default() -> Self {
        Self::new()
    }
}

impl GixFixture {
    pub fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        gix::init_bare(directory.path()).unwrap();
        let checked =
            trail_repo_check::check(trail_discover::discover(directory.path()).unwrap()).unwrap();
        Self {
            _directory: directory,
            checked,
        }
    }

    pub fn open(&self) -> Git {
        Git::open(&self.checked, Durability::Off).unwrap()
    }

    pub fn path(&self) -> &Path {
        self.checked.location().common_dir()
    }
}

#[cfg(test)]
mod tests {
    use trail_backend::Backend;

    use super::GixFixture;

    #[test]
    fn a_temporary_repository_survives_reopening_and_is_removed_on_drop() {
        let fixture = GixFixture::new();
        let path = fixture.path().to_owned();
        let blob = {
            let first = fixture.open();
            let guard = first.lock(|_| {}).unwrap();
            first.write_blob(&guard, b"kept in the fixture").unwrap()
        };

        assert_eq!(fixture.open().blob(blob).unwrap(), b"kept in the fixture");
        drop(fixture);
        assert!(!path.exists());
    }
}
