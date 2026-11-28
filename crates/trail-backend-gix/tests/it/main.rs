use std::path::Path;

use trail_backend::{BLOB_MODE, Backend, Commit, CommitMeta, Entry, Swap};
use trail_backend_gix::Git;
use trail_backend_mem::Mem;
use trail_layout::StoreRef;
use trail_op::EntityType;
use trail_testkit::Fixture;

const META: CommitMeta<'static> = CommitMeta {
    name: "Trail Dev",
    email: "trail@example.com",
    seconds: 100,
    message: "Test write\n",
};
const TASKS: StoreRef = StoreRef::Entity(EntityType::Task);

fn exercise_cas<B: Backend>(backend: &B) -> B::Id {
    let guard = backend.lock(|_| {}).unwrap();
    let bytes = b"first blob\n";
    let blob = backend.write_blob(&guard, bytes).unwrap();
    assert_eq!(backend.blob(blob).unwrap(), bytes);
    assert_eq!(backend.write_blob(&guard, bytes).unwrap(), blob);
    let entries = vec![Entry {
        name: b"first".to_vec(),
        mode: BLOB_MODE,
        id: blob,
    }];
    let tree = backend.write_tree(&guard, entries.clone()).unwrap();
    assert_eq!(backend.tree(tree).unwrap(), entries);
    let commit = Commit {
        tree,
        parents: vec![],
    };
    let first = backend.write_commit(&guard, commit.clone(), &META).unwrap();
    assert_eq!(backend.commit(first).unwrap(), commit);
    assert_eq!(backend.tip(TASKS).unwrap(), None);
    assert_eq!(
        backend
            .compare_and_swap(&guard, TASKS, None, first)
            .unwrap(),
        Swap::Moved
    );
    assert_eq!(backend.tip(TASKS).unwrap(), Some(first));
    assert_eq!(
        backend
            .compare_and_swap(&guard, TASKS, None, first)
            .unwrap(),
        Swap::Stale {
            actual: Some(first)
        }
    );

    let commit = Commit {
        tree,
        parents: vec![first],
    };
    let second = backend.write_commit(&guard, commit, &META).unwrap();
    assert_eq!(
        backend
            .compare_and_swap(&guard, TASKS, None, second)
            .unwrap(),
        Swap::Stale {
            actual: Some(first)
        }
    );
    assert_eq!(
        backend
            .compare_and_swap(&guard, TASKS, Some(first), second)
            .unwrap(),
        Swap::Moved
    );
    assert_eq!(
        backend
            .compare_and_swap(&guard, TASKS, Some(first), first)
            .unwrap(),
        Swap::Stale {
            actual: Some(second)
        }
    );
    assert_eq!(backend.tip(TASKS).unwrap(), Some(second));
    assert_eq!(backend.entity_tips().unwrap(), [(TASKS, second)]);
    second
}

#[test]
fn mem_reads_objects_and_moves_only_the_expected_ref() {
    exercise_cas(&Mem::default());
}

#[test]
fn git_reads_objects_and_moves_only_the_expected_ref() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    let refs_before = refs_except_trail(&fixture, &repo);
    let backend = open(&repo);
    let tip = exercise_cas(&backend);
    assert_eq!(
        fixture.git(&repo, &["rev-parse", TASKS.as_str()]).stdout,
        format!("{tip}\n").as_bytes()
    );
    assert_eq!(refs_except_trail(&fixture, &repo), refs_before);
    assert_eq!(
        fixture
            .git(
                &repo,
                &[
                    "show",
                    "-s",
                    "--format=%an <%ae> / %cn <%ce> / %at / %s",
                    TASKS.as_str()
                ]
            )
            .stdout,
        b"Trail Dev <trail@example.com> / Trail Dev <trail@example.com> / 100 / Test write\n"
    );
}

#[test]
fn a_linked_worktree_reports_the_canonical_common_directory_when_waiting_for_the_lock() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    let worktree = fixture.git_worktree(&repo, "linked");
    let holder = open(&repo);
    let guard = holder.lock(|_| unreachable!()).unwrap();
    let backend = open(&worktree);

    let mut notice = String::new();
    let _guard = backend
        .lock(|waiting| {
            notice = waiting.to_string();
            drop(guard);
        })
        .unwrap();

    let expected = format!(
        "Waiting for the Trail lock at {} (holder:",
        repo.join(".git/trail/lock").display()
    );
    assert!(notice.starts_with(&expected), "{notice:?}");
}

#[test]
fn reads_loose_before_a_fresh_packed_ref_snapshot() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    let backend = open(&repo);
    let old = exercise_cas(&backend);
    fixture.git(&repo, &["pack-refs", "--all"]);
    assert_eq!(backend.tip(TASKS).unwrap(), Some(old));

    let head = fixture.git(&repo, &["rev-parse", "HEAD"]);
    let head = std::str::from_utf8(&head.stdout).unwrap().trim();
    fixture.git(&repo, &["update-ref", TASKS.as_str(), head]);
    let new = backend.tip(TASKS).unwrap().unwrap();
    assert_ne!(new, old);
    assert_eq!(new.to_string(), head);

    fixture.git(&repo, &["pack-refs", "--all"]);
    assert_eq!(backend.tip(TASKS).unwrap(), Some(new));
    let guard = backend.lock(|_| {}).unwrap();
    assert_eq!(
        backend
            .compare_and_swap(&guard, TASKS, Some(old), old)
            .unwrap(),
        Swap::Stale { actual: Some(new) }
    );
    assert_eq!(
        backend
            .compare_and_swap(&guard, TASKS, Some(new), old)
            .unwrap(),
        Swap::Moved
    );
}

#[test]
fn writing_existing_bytes_refreshes_the_loose_object() {
    use std::{fs, time::SystemTime};

    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    let backend = open(&repo);
    let guard = backend.lock(|_| {}).unwrap();
    let bytes = b"reused despite prune\n";
    let id = backend.write_blob(&guard, bytes).unwrap();
    let hex = id.to_string();
    let path = repo.join(".git/objects").join(&hex[..2]).join(&hex[2..]);
    let object = fs::File::open(&path).unwrap();
    object.set_modified(SystemTime::UNIX_EPOCH).unwrap();
    assert_eq!(
        object.metadata().unwrap().modified().unwrap(),
        SystemTime::UNIX_EPOCH
    );

    assert_eq!(backend.write_blob(&guard, bytes).unwrap(), id);
    assert!(fs::metadata(path).unwrap().modified().unwrap() > SystemTime::UNIX_EPOCH);
}

#[test]
fn does_not_follow_a_symbolic_store_ref() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    let backend = open(&repo);
    let new = exercise_cas(&backend);
    fixture.git(&repo, &["symbolic-ref", TASKS.as_str(), "refs/heads/main"]);
    let before = refs_except_trail(&fixture, &repo);
    let guard = backend.lock(|_| {}).unwrap();
    assert!(backend.tip(TASKS).is_err());
    assert!(backend.compare_and_swap(&guard, TASKS, None, new).is_err());
    assert_eq!(refs_except_trail(&fixture, &repo), before);
    assert_eq!(
        fixture.git(&repo, &["symbolic-ref", TASKS.as_str()]).stdout,
        b"refs/heads/main\n"
    );
}

fn open(repo: &Path) -> Git {
    let checked = trail_repo_check::check(trail_discover::discover(repo).unwrap()).unwrap();
    Git::open(&checked, trail_fsync::Durability::Full).unwrap()
}

fn refs_except_trail(fixture: &Fixture, repo: &Path) -> Vec<Vec<u8>> {
    fixture
        .git(repo, &["for-each-ref", "--format=%(refname) %(objectname)"])
        .stdout
        .split(|&byte| byte == b'\n')
        .filter(|line| !line.starts_with(b"refs/trail/"))
        .map(<[u8]>::to_vec)
        .collect()
}
