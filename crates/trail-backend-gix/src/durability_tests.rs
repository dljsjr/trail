use std::{
    cell::RefCell,
    collections::BTreeSet,
    path::{Path, PathBuf},
    rc::Rc,
};

use trail_backend::BLOB_MODE;
use trail_fsync::{Event, Method};
use trail_testkit::Fixture;

use super::*;

#[cfg(target_os = "linux")]
const OBJECT_WRITEOUT: Method = Method::SyncFileRange;
#[cfg(target_os = "macos")]
const OBJECT_WRITEOUT: Method = Method::Fsync;

#[cfg(target_os = "linux")]
const FULL: Method = Method::Fsync;
#[cfg(target_os = "macos")]
const FULL: Method = Method::FullFsync;

const META: CommitMeta<'static> = CommitMeta {
    name: "Trail",
    email: "trail@example.com",
    seconds: 1,
    message: "Test\n",
};

#[test]
fn store_write_orders_objects_then_ref_lock_then_rename_then_ref_directory() {
    #[cfg(target_os = "linux")]
    let ordered = Method::Fsync;
    #[cfg(target_os = "macos")]
    let ordered = Method::BarrierFsync;
    for (mode, flush) in [
        (Durability::Full, Some(FULL)),
        (Durability::Ordered, Some(ordered)),
        (Durability::Off, None),
    ] {
        assert_write_order(mode, flush);
    }
}

fn assert_write_order(mode: Durability, flush: Option<Method>) {
    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    let common = path.join(".git");
    let objects = common.join("objects");
    let ref_directory = common.join("refs/trail");
    let ref_file = ref_directory.join("config");
    let lock_file = ref_file.with_extension("lock");
    let (backend, observed) = observe(&path, mode);
    let guard = backend.lock(|_| unreachable!()).unwrap();
    let blob = backend.write_blob(&guard, b"durability test\n").unwrap();
    let tree = backend
        .write_tree(
            &guard,
            vec![Entry {
                name: b"test".to_vec(),
                mode: BLOB_MODE,
                id: blob,
            }],
        )
        .unwrap();
    let commit = backend
        .write_commit(
            &guard,
            Commit {
                tree,
                parents: vec![],
            },
            &META,
        )
        .unwrap();

    assert_eq!(
        backend
            .compare_and_swap(&guard, StoreRef::Config, None, commit)
            .unwrap(),
        Swap::Moved
    );

    let mut expected = Vec::new();
    if let Some(method) = flush {
        let mut directories = BTreeSet::new();
        for id in BTreeSet::from([blob, tree, commit]) {
            let hex = id.to_string();
            let dir = objects.join(&hex[..2]);
            expected.push((dir.join(&hex[2..]), Some(OBJECT_WRITEOUT)));
            directories.insert(dir);
        }
        expected.extend(
            directories
                .into_iter()
                .map(|dir| (dir, Some(Method::Fsync))),
        );
        expected.push((objects, Some(Method::Fsync)));
        expected.push((lock_file, Some(method)));
    }
    expected.push((ref_file, None));
    if let Some(method) = flush {
        expected.push((common.join("refs"), Some(Method::Fsync)));
        expected.push((ref_directory, Some(method)));
    }
    assert_eq!(*observed.borrow(), expected, "{mode:?}");
}

#[test]
fn read_back_writes_a_deleted_object_again_and_makes_it_durable() {
    for (mode, flush) in [(Durability::Full, Some(FULL)), (Durability::Off, None)] {
        let fixture = Fixture::new();
        let path = fixture.git_repo("repo");
        let objects = path.join(".git/objects");
        let (backend, observed) = observe(&path, mode);
        let guard = backend.lock(|_| unreachable!()).unwrap();
        let blob = backend.write_blob(&guard, b"pruned\n").unwrap();
        let entries = vec![Entry {
            name: b"test".to_vec(),
            mode: BLOB_MODE,
            id: blob,
        }];
        let tree = backend.write_tree(&guard, entries).unwrap();
        let commit = Commit {
            tree,
            parents: vec![],
        };
        let commit = backend.write_commit(&guard, commit, &META).unwrap();
        backend
            .compare_and_swap(&guard, StoreRef::Config, None, commit)
            .unwrap();
        let hex = blob.to_string();
        let directory = objects.join(&hex[..2]);
        let file = directory.join(&hex[2..]);
        fs::remove_file(&file).unwrap();
        observed.borrow_mut().clear();

        backend.read_back(&guard, commit).unwrap();

        assert!(file.exists(), "{mode:?}");
        let expected = match flush {
            Some(method) => vec![
                (file, Some(OBJECT_WRITEOUT)),
                (directory, Some(Method::Fsync)),
                (objects.clone(), Some(Method::Fsync)),
                (objects, Some(method)),
            ],
            None => vec![],
        };
        assert_eq!(*observed.borrow(), expected, "{mode:?}");
    }
}

#[test]
fn read_back_does_not_trust_a_pack_that_a_gc_deleted() {
    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    let (backend, _) = observe(&path, Durability::Off);
    let guard = backend.lock(|_| unreachable!()).unwrap();
    let blob = backend
        .write_blob(&guard, b"packed, then dropped\n")
        .unwrap();
    let tree = backend.write_tree(&guard, vec![]).unwrap();
    let commit = Commit {
        tree,
        parents: vec![],
    };
    let commit = backend.write_commit(&guard, commit, &META).unwrap();
    let ids = fixture.root().join("ids");
    fs::write(&ids, format!("{blob}\n")).unwrap();
    let packed = fixture
        .command("git", &path)
        .args(["pack-objects", "-q", ".git/objects/pack/pack"])
        .stdin(fs::File::open(ids).unwrap())
        .output()
        .unwrap();
    assert!(packed.status.success());
    fixture.git(&path, &["prune-packed"]);
    let hex = blob.to_string();
    let loose = path.join(".git/objects").join(&hex[..2]).join(&hex[2..]);
    assert!(!loose.exists());
    // The backend maps the pack now, and keeps it mapped after the file is gone.
    assert_eq!(backend.blob(blob).unwrap(), b"packed, then dropped\n");
    for entry in fs::read_dir(path.join(".git/objects/pack")).unwrap() {
        fs::remove_file(entry.unwrap().path()).unwrap();
    }

    backend.read_back(&guard, commit).unwrap();

    assert!(loose.exists());
}

#[test]
fn read_back_reports_a_parent_that_is_gone() {
    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    let (backend, _) = observe(&path, Durability::Off);
    let guard = backend.lock(|_| unreachable!()).unwrap();
    let tree = backend.write_tree(&guard, vec![]).unwrap();
    let base = Commit {
        tree,
        parents: vec![],
    };
    let base = backend.write_commit(&guard, base, &META).unwrap();
    backend.read_back(&guard, base).unwrap();
    let next = Commit {
        tree,
        parents: vec![base],
    };
    let next = backend.write_commit(&guard, next, &META).unwrap();
    fs::remove_file(loose_file(&path, base)).unwrap();

    let error = backend.read_back(&guard, next).unwrap_err();

    assert_eq!(
        error.to_string(),
        format!("Trail data is damaged: couldn't read Git commit {base} after saving your change")
    );
}

#[test]
fn read_back_reports_a_new_object_that_is_there_but_unreadable() {
    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    let (backend, _) = observe(&path, Durability::Off);
    let guard = backend.lock(|_| unreachable!()).unwrap();
    let blob = backend.write_blob(&guard, b"truncated\n").unwrap();
    let tree = backend.write_tree(&guard, vec![]).unwrap();
    let commit = Commit {
        tree,
        parents: vec![],
    };
    let commit = backend.write_commit(&guard, commit, &META).unwrap();
    let file = loose_file(&path, blob);
    // Loose objects are read-only.
    fs::remove_file(&file).unwrap();
    fs::write(&file, b"not zlib").unwrap();

    let error = backend.read_back(&guard, commit).unwrap_err();

    assert_eq!(
        error.to_string(),
        format!("Trail data is damaged: couldn't read Git blob {blob} after saving your change")
    );
    assert_eq!(fs::read(file).unwrap(), b"not zlib");
}

fn loose_file(repo: &Path, id: gix::ObjectId) -> PathBuf {
    let hex = id.to_string();
    repo.join(".git/objects").join(&hex[..2]).join(&hex[2..])
}

#[test]
fn fast_forward_adoption_flushes_only_the_ref() {
    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    let (backend, observed) = observe(&path, Durability::Full);
    let guard = backend.lock(|_| unreachable!()).unwrap();
    let tree = backend.write_tree(&guard, vec![]).unwrap();
    let base = backend
        .write_commit(
            &guard,
            Commit {
                tree,
                parents: vec![],
            },
            &META,
        )
        .unwrap();
    let next = backend
        .write_commit(
            &guard,
            Commit {
                tree,
                parents: vec![base],
            },
            &META,
        )
        .unwrap();
    let name = StoreRef::Entity(trail_op::EntityType::Task);
    assert_eq!(
        backend.compare_and_swap(&guard, name, None, base).unwrap(),
        Swap::Moved
    );
    observed.borrow_mut().clear();

    assert_eq!(
        backend
            .compare_and_swap(&guard, name, Some(base), next)
            .unwrap(),
        Swap::Moved
    );

    let directory = path.join(".git/refs/trail");
    assert_eq!(
        *observed.borrow(),
        [
            (directory.join("tasks.lock"), Some(FULL)),
            (directory.join("tasks"), None),
            (directory, Some(FULL)),
        ]
    );
}

#[test]
fn a_compare_and_swap_to_the_current_tip_needs_no_ref_flush() {
    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    let (backend, observed) = observe(&path, Durability::Full);
    let name = StoreRef::Entity(trail_op::EntityType::Task);
    fixture.git(&path, &["update-ref", name.as_str(), "HEAD"]);
    let guard = backend.lock(|_| unreachable!()).unwrap();
    let current = backend.tip(name).unwrap();

    assert_eq!(
        backend
            .compare_and_swap(&guard, name, current, current.unwrap())
            .unwrap(),
        Swap::Moved
    );

    assert!(observed.borrow().is_empty());
}

#[test]
fn a_failed_object_sync_does_not_move_the_ref() {
    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    let (backend, observed) = observe(&path, Durability::Full);
    let guard = backend.lock(|_| unreachable!()).unwrap();
    let tree = backend.write_tree(&guard, vec![]).unwrap();
    let id = backend
        .write_commit(
            &guard,
            Commit {
                tree,
                parents: vec![],
            },
            &META,
        )
        .unwrap();
    let hex = id.to_string();
    let commit_file = path.join(".git/objects").join(&hex[..2]).join(&hex[2..]);
    fs::remove_file(&commit_file).unwrap();

    let result = backend.compare_and_swap(&guard, StoreRef::Config, None, id);

    assert!(
        matches!(result, Err(Error::Durability(trail_fsync::Error::Sync { path, .. })) if path == commit_file)
    );
    assert_eq!(backend.tip(StoreRef::Config).unwrap(), None);
    assert!(
        observed
            .borrow()
            .iter()
            .all(|(event_path, _)| event_path.starts_with(path.join(".git/objects")))
    );
}

type Events = Rc<RefCell<Vec<(PathBuf, Option<Method>)>>>;

fn observe(path: &Path, mode: Durability) -> (Git, Events) {
    let checked = trail_repo_check::check(trail_discover::discover(path).unwrap()).unwrap();
    let mut backend = Git::open(&checked, mode).unwrap();
    let observed = Events::default();
    let record = Rc::clone(&observed);
    backend.observe = Some(Box::new(move |event| {
        let step = match event {
            Event::Sync { path, method } => (path.to_owned(), Some(method)),
            Event::Renamed { destination } => (destination.to_owned(), None),
        };
        assert!(step.0.exists(), "{} does not exist", step.0.display());
        record.borrow_mut().push(step);
    }));
    (backend, observed)
}
