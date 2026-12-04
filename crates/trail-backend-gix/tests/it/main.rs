mod commits;
mod messages;

use std::path::Path;

use trail_backend_gix::{BLOB_MODE, Commit, CommitMeta, Entry, Git, Swap};
use trail_layout::StoreRef;
use trail_object_id::ObjectId;
use trail_op::EntityType;
use trail_testkit::Fixture;

const META: CommitMeta<'static> = CommitMeta {
    name: "Trail Dev",
    email: "trail@example.com",
    seconds: 100,
    message: "Test write\n",
};
const TASKS: StoreRef = StoreRef::Entity(EntityType::Task);

fn exercise_cas(backend: &Git) -> ObjectId {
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

fn refuses_to_confirm_a_commit_whose_parent_cannot_be_read(backend: &Git, gone: ObjectId) {
    let guard = backend.lock(|_| {}).unwrap();
    let tree = backend.write_tree(&guard, vec![]).unwrap();
    let commit = Commit {
        tree,
        parents: vec![gone],
    };
    let commit = backend.write_commit(&guard, commit, &META).unwrap();

    assert!(backend.read_back(&guard, commit).is_err());
}

#[test]

fn git_refuses_to_confirm_a_commit_whose_parent_cannot_be_read() {
    let fixture = Fixture::new();
    let backend = open(&fixture.git_repo("repo"));
    let gone = [0xaa; 20].into();
    refuses_to_confirm_a_commit_whose_parent_cannot_be_read(&backend, gone);
}

#[test]
fn a_linked_worktree_waits_for_the_lock_of_its_common_directory() {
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

    assert!(
        notice.starts_with("Waiting for another Trail command to finish"),
        "{notice:?}"
    );
}

#[test]
fn tracking_tips_use_the_selected_remote_and_read_loose_and_packed_refs() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    let backend = open(&repo);
    let old = exercise_cas(&backend);
    for name in [
        "refs/trail-remotes/fork/config",
        "refs/trail-remotes/fork/tasks",
        "refs/trail-remotes/fork-2/projects",
    ] {
        fixture.git(&repo, &["update-ref", name, &old.to_string()]);
    }
    fixture.git(&repo, &["pack-refs", "--all"]);
    fixture.git(
        &repo,
        &["update-ref", "refs/trail-remotes/fork/tasks", "HEAD"],
    );
    let head = fixture.git(&repo, &["rev-parse", "HEAD"]);
    let head = std::str::from_utf8(&head.stdout).unwrap().trim();

    let tips = backend.tracking_tips(&"fork".parse().unwrap()).unwrap();

    assert_eq!(tips.tip(StoreRef::Config), Some(old));
    assert_eq!(tips.tip(TASKS).unwrap().to_string(), head);
    assert_eq!(tips.tip(StoreRef::Entity(EntityType::Project)), None);
    assert!(tips.has_non_config_refs());
}

#[test]
fn a_tracking_namespace_with_only_an_unrecognized_ref_is_not_empty() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    fixture.git(
        &repo,
        &["update-ref", "refs/trail-remotes/fork/future/data", "HEAD"],
    );

    let tips = open(&repo).tracking_tips(&"fork".parse().unwrap()).unwrap();

    assert!(tips.has_non_config_refs());
    assert_eq!(tips.tip(StoreRef::Config), None);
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

#[test]
fn an_object_the_repository_lacks_is_told_apart_from_one_it_holds() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    let backend = open(&repo);
    let held = String::from_utf8(fixture.git(&repo, &["rev-parse", "HEAD"]).stdout).unwrap();

    assert!(
        backend
            .has_object(held.trim_end().parse().unwrap())
            .unwrap()
    );
    assert!(!backend.has_object([0xff; 20].into()).unwrap());
}

#[test]
fn an_object_that_cannot_be_read_is_neither_held_nor_lacking() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    let backend = open(&repo);
    let damaged = ObjectId::from([0xfe; 20]);
    let hex = damaged.to_string();
    let directory = repo.join(".git/objects").join(&hex[..2]);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join(&hex[2..]), "not a Git object").unwrap();

    let error = backend.has_object(damaged).unwrap_err();

    assert_eq!(
        error.to_string(),
        format!("Couldn't look up Git object {damaged}")
    );
}

#[test]
fn an_unreadable_pack_directory_leaves_no_object_known_to_be_missing() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    let packs = repo.join(".git/objects/pack");
    let backend = open(&repo);
    std::fs::set_permissions(&packs, std::fs::Permissions::from_mode(0o000)).unwrap();

    let result = backend.has_object([0xff; 20].into());

    std::fs::set_permissions(&packs, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(result.is_err(), "{result:?}");
}

fn open(repo: &Path) -> Git {
    let checked = trail_repository::open(repo).unwrap();
    Git::open(&checked, trail_fsync::Durability::On).unwrap()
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
