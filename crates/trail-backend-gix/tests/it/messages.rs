use std::{io, path::PathBuf};

use gix::objs::Kind;
use trail_backend_gix::Error;
use trail_backend_gix::Git;
use trail_fsync::Durability;
use trail_layout::StoreRef;
use trail_object_id::ObjectId;
use trail_recovery::{Recover, Recovery};
use trail_testkit::Fixture;

#[test]
fn each_error_names_what_trail_could_not_do_with_git() {
    let path = PathBuf::from("/work/repo/.git");
    let id: ObjectId = "4b825dc642cb6eb9a060e54bf8d69288fbee4904".parse().unwrap();
    let cases = [
        (
            Error::LockDirectory {
                path: path.clone(),
                source: io::Error::other("bad"),
            },
            "Couldn't create the lock file's directory: /work/repo/.git".to_owned(),
        ),
        (
            Error::ReadRef {
                name: StoreRef::Config.to_string(),
                source: "bad".into(),
            },
            "Couldn't read Git ref `refs/trail/config`".to_owned(),
        ),
        (
            Error::ObjectStore {
                path: path.clone(),
                source: io::Error::other("bad"),
            },
            "Couldn't open the Git object store: /work/repo/.git".to_owned(),
        ),
        (
            Error::ReadBack {
                kind: Kind::Tree,
                id,
                source: "bad".into(),
            },
            format!("Trail data is damaged: couldn't read Git tree {id} after saving your change"),
        ),
        (
            Error::SymbolicRef(StoreRef::Config.to_string()),
            "Trail data is damaged: Git ref `refs/trail/config` points to another ref instead of a commit"
                .to_owned(),
        ),
        (
            Error::ReadObject {
                kind: Kind::Tree,
                id,
                source: "bad".into(),
            },
            format!("Couldn't read Git tree {id}"),
        ),
        (
            Error::FindObject {
                id,
                source: "bad".into(),
            },
            format!("Couldn't look up Git object {id}"),
        ),
        (
            Error::WriteObject {
                kind: Kind::Blob,
                source: "bad".into(),
            },
            "Couldn't write a Git blob".to_owned(),
        ),
        (
            Error::TrackingRefs(gix::Error::from_error(io::Error::other("bad"))),
            "Couldn't read the Git refs under `refs/trail-remotes/`".to_owned(),
        ),
        (
            Error::MoveRef {
                name: StoreRef::Config,
                source: gix::Error::from_error(io::Error::other("bad")),
            },
            "Couldn't update Git ref `refs/trail/config`".to_owned(),
        ),
        (
            Error::Mode(0o100755),
            "Can't write a Git tree entry with mode 100755".to_owned(),
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn a_lock_or_durability_failure_shows_its_own_message() {
    let lock = trail_lock::Error::Busy {
        path: PathBuf::from("/work/repo/.git/trail/lock"),
        timeout: std::time::Duration::from_mins(10),
    };
    let durability = trail_fsync::Error::InvalidDurability("x".to_owned());

    assert_eq!(
        Error::from(lock).to_string(),
        "Gave up after waiting 10 minutes for another Trail command"
    );
    assert_eq!(
        Error::from(durability).to_string(),
        "Git setting `trail.durability` must be `on` or `off`, not `x`"
    );
}

#[test]
fn a_repository_that_cannot_be_opened_is_named() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    let checked = trail_repository::open(&repo).unwrap();
    std::fs::remove_file(repo.join(".git/HEAD")).unwrap();

    let error = Git::open(&checked, Durability::Off).err().unwrap();

    assert_eq!(
        error.to_string(),
        format!(
            "Couldn't open the Git repository: {}",
            repo.join(".git").display()
        )
    );
}

#[test]
fn only_a_bug_writes_a_tree_entry_that_git_cannot_hold() {
    assert_eq!(Error::Mode(0o100755).recovery(), Some(Recovery::Bug));
    assert_eq!(Error::SymbolicRef("x".to_owned()).recovery(), None);
}
