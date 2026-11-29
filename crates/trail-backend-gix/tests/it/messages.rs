use std::{io, path::PathBuf};

use gix::objs::Kind;
use trail_backend_gix::Error;
use trail_backend_gix::Git;
use trail_fsync::Durability;
use trail_layout::StoreRef;
use trail_testkit::Fixture;

#[test]
fn each_error_names_what_trail_could_not_do_with_git() {
    let path = PathBuf::from("/work/repo/.git");
    let id = gix::ObjectId::empty_tree(gix::hash::Kind::Sha1);
    let cases = [
        (
            Error::LockDirectory {
                path: path.clone(),
                source: io::Error::other("bad"),
            },
            "Trail cannot create the directory for its lock file: /work/repo/.git".to_owned(),
        ),
        (
            Error::ReadRef {
                name: StoreRef::Config,
                source: "bad".into(),
            },
            "Trail cannot read this Git ref: refs/trail/config".to_owned(),
        ),
        (
            Error::SymbolicRef(StoreRef::Config),
            "The Git ref refs/trail/config points to another ref. Trail needs a ref that points straight to a commit.".to_owned(),
        ),
        (
            Error::ReadObject {
                kind: Kind::Tree,
                id,
                source: "bad".into(),
            },
            format!("Trail cannot read this Git tree: {id}"),
        ),
        (
            Error::WriteObject {
                kind: Kind::Blob,
                source: "bad".into(),
            },
            "Trail cannot write a Git blob.".to_owned(),
        ),
        (
            Error::Mode(0o100755),
            "Trail cannot write a Git tree entry with mode 100755.".to_owned(),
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
        "Another Trail command did not finish within 600 seconds. Run your command again. Lock file: /work/repo/.git/trail/lock"
    );
    assert_eq!(
        Error::from(durability).to_string(),
        "The Git setting trail.durability is \"x\". Use full, ordered, or off."
    );
}

#[test]
fn a_repository_that_cannot_be_opened_is_named() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    let checked = trail_repo_check::check(trail_discover::discover(&repo).unwrap()).unwrap();
    std::fs::remove_file(repo.join(".git/HEAD")).unwrap();

    let error = Git::open(&checked, Durability::Off).err().unwrap();

    assert_eq!(
        error.to_string(),
        format!(
            "Trail cannot open the Git repository: {}",
            repo.join(".git").display()
        )
    );
}
