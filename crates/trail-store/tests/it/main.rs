// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::panic, clippy::unreachable, clippy::unwrap_used)]

mod added;
mod concurrent;
mod gc;
mod integration;
mod join;
mod messages;
mod snapshot;
mod transaction;

use std::path::Path;

use trail_backend_gix::{BLOB_MODE, Commit, CommitMeta, Entry, Git, Swap};
use trail_layout::DATA_REF;
use trail_object_id::ObjectId;
use trail_op::{EntityType, Record};
use trail_store::{
    Error, MergeLog, MergeObserver, Movement, RefObserver, Snapshot, Store, StoredLog,
};
use trail_testkit::{Fixture, GixFixture};

const GOOD_CONFIG: &[u8] = b"{\"format\":1,\"store\":\"00000000000000000000000000\"}\n";

const META: CommitMeta<'static> = CommitMeta {
    name: "Store Writer",
    email: "writer@example.com",
    seconds: 100,
    message: "Initialize Trail\n",
};

/// Each movement, with the number of records of a write.
#[derive(Default)]
struct Observer(Vec<(Option<ObjectId>, ObjectId, Option<usize>)>);

impl RefObserver for Observer {
    fn moved(&mut self, old: Option<ObjectId>, new: ObjectId, movement: Movement<'_>) {
        let written = match movement {
            Movement::KnownIntroductions { appended } => Some(appended.len()),
            Movement::NeedsHistoryWalk => None,
        };
        self.0.push((old, new, written));
    }
}

/// Storage tests cover the tree mechanics without applying domain rules.
struct UncheckedMerge;

impl MergeObserver for UncheckedMerge {
    type Error = std::convert::Infallible;

    fn check(&mut self, _: &Snapshot<'_>, _: EntityType, _: &StoredLog) -> Result<(), Self::Error> {
        Ok(())
    }

    fn augment(&mut self, _: &Store, _: MergeLog<'_>) -> Result<Vec<Record>, Self::Error> {
        Ok(Vec::new())
    }
}

fn open_git(path: &Path) -> Git {
    let checked = trail_repository::open(path).unwrap();
    Git::open(
        &checked,
        trail_git_config::GitConfig::open(&checked)
            .unwrap()
            .settings()
            .unwrap()
            .durability,
    )
    .unwrap()
}

fn creates_only_the_immutable_config_ref(fresh: impl Fn() -> Git) {
    assert!(matches!(Store::open(fresh()), Err(Error::MissingConfig)));
    let mut observed = Observer(Vec::new());
    let store = Store::init(fresh(), &META, |_| {}, &mut observed).unwrap();
    let tip = store.tip().unwrap();
    assert_eq!(observed.0, [(None, tip, Some(0))]);
}

#[test]
fn init_writes_only_the_data_ref_with_config_at_its_root() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    Store::init(open_git(&repo), &META, |_| {}, &mut ()).unwrap();

    let refs = fixture.git(
        &repo,
        &["for-each-ref", "--format=%(refname)", "refs/trail/"],
    );
    assert_eq!(refs.stdout, b"refs/trail/data\n");
    let root = fixture.git(&repo, &["ls-tree", "--name-only", "refs/trail/data"]);
    assert_eq!(root.stdout, b"config.json\n");
}

fn raw_ref(
    backend: &Git,
    bytes: &[u8],
    mode: u16,
    extra: bool,
    parents: Vec<ObjectId>,
) -> ObjectId {
    let guard = backend.lock(|_| {}).unwrap();
    let id = backend.write_blob(&guard, bytes).unwrap();
    let mut entries = vec![Entry {
        name: b"config.json".to_vec(),
        mode,
        id,
    }];
    if extra {
        entries[0].name = b"extra".to_vec();
    }
    let tree = backend.write_tree(&guard, entries).unwrap();
    let commit = backend
        .write_commit(&guard, Commit { tree, parents }, &META)
        .unwrap();
    assert_eq!(
        backend.compare_and_swap(&guard, None, commit).unwrap(),
        Swap::Moved
    );
    commit
}

fn refuses_invalid_config_commits(fresh: impl Fn() -> Git) {
    let good = GOOD_CONFIG;
    for (bytes, mode, extra) in [
        (good, 0o100755, false),
        (good, 0o100664, false),
        (good, BLOB_MODE, true),
        (&good[..good.len() - 1], BLOB_MODE, false),
        (
            &b"{\"extra\":true,\"format\":1,\"store\":\"00000000000000000000000000\"}\n"[..],
            BLOB_MODE,
            false,
        ),
    ] {
        let backend = fresh();
        raw_ref(&backend, bytes, mode, extra, vec![]);
        let error = Store::open(backend).err().unwrap();
        if mode != BLOB_MODE || extra {
            assert!(matches!(error, Error::ConfigTree { .. }), "{error}");
        } else {
            assert!(matches!(error, Error::ConfigBytes { .. }), "{error}");
        }
    }
}

#[test]
fn a_config_from_a_newer_trail_is_newer_data_not_damage() {
    let repo = GixFixture::new();
    let backend = repo.open();
    raw_ref(
        &backend,
        b"{\"format\":2,\"store\":\"00000000000000000000000000\"}\n",
        BLOB_MODE,
        false,
        vec![],
    );

    let error = Store::open(backend).err().unwrap();

    assert!(matches!(error, Error::NewerConfig(2)), "{error}");
}

#[test]
fn git_refuses_invalid_config_commits() {
    use std::cell::Cell;
    let fixture = Fixture::new();
    let count = Cell::new(0);
    refuses_invalid_config_commits(|| {
        let i = count.get();
        count.set(i + 1);
        open_git(&fixture.bare_repo(&format!("bad-config-{i}")))
    });
}

fn refuses_reinitialization(backend: Git) -> ObjectId {
    let tip = raw_ref(&backend, GOOD_CONFIG, BLOB_MODE, false, vec![]);
    let mut observer = Observer(Vec::new());
    assert!(matches!(
        Store::init(backend, &META, |_| {}, &mut observer),
        Err(Error::AlreadyInitialized)
    ));
    assert!(observer.0.is_empty());
    tip
}

#[test]
fn git_refuses_to_reinitialize_the_store() {
    let fixture = Fixture::new();
    let path = fixture.bare_repo("repo");
    let tip = refuses_reinitialization(open_git(&path));
    let store = Store::open(open_git(&path)).unwrap();
    assert_eq!(store.tip().unwrap(), tip);
}

/// What `init` and `open` each say about a repository with these refs.
fn refusals_beside(refs: &[&str], packed: bool) -> [Option<Error>; 2] {
    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    for name in refs {
        fixture.git(&path, &["update-ref", name, "HEAD"]);
    }
    if packed {
        fixture.git(&path, &["pack-refs", "--all"]);
    }
    let mut observer = Observer(Vec::new());
    let init = Store::init(open_git(&path), &META, |_| {}, &mut observer).err();
    assert!(observer.0.is_empty());
    assert_eq!(open_git(&path).tip().unwrap(), None);
    [init, Store::open(open_git(&path)).err()]
}

#[test]
fn git_names_every_remote_whose_unjoined_data_stops_open_and_init() {
    let refs = [
        "refs/trail-remotes/upstream/data",
        "refs/trail-remotes/upstream/tasks",
        "refs/trail-remotes/fork/data",
    ];
    for packed in [false, true] {
        for error in refusals_beside(&refs[..2], packed) {
            assert!(
                matches!(&error, Some(Error::TrackedStore { first, rest })
                    if first.as_str() == "upstream" && rest.is_empty()),
                "packed {packed}: {error:?}"
            );
        }
        for error in refusals_beside(&refs, packed) {
            assert!(
                matches!(&error, Some(Error::TrackedStore { first, rest })
                    if first.as_str() == "fork" && rest.len() == 1 && rest[0].as_str() == "upstream"),
                "packed {packed}: {error:?}"
            );
        }
    }
}

#[test]
fn git_names_a_remote_it_can_sync_with_beside_a_ref_that_names_none() {
    let refs = [
        "refs/trail-remotes/@mirror/data",
        "refs/trail-remotes/origin/data",
    ];

    for error in refusals_beside(&refs, false) {
        assert!(
            matches!(&error, Some(Error::TrackedStore { first, rest })
                if first.as_str() == "origin" && rest.is_empty()),
            "{error:?}"
        );
    }
}

#[test]
fn git_refuses_a_tracking_ref_that_names_no_remote_trail_can_sync_with() {
    let name = "refs/trail-remotes/@mirror/data";

    for error in refusals_beside(&[name], false) {
        assert!(
            matches!(&error, Some(Error::TrackingRefName(named)) if named == name),
            "{error:?}"
        );
    }
}

#[test]
fn git_ignores_a_reserved_ref_during_init_and_open() {
    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    let names = ["refs/trail/reserved", "refs/trail-remotes/fork/future/data"];
    for name in names {
        fixture.git(&path, &["update-ref", name, "HEAD"]);
    }
    let before = names.map(|name| fixture.git(&path, &["rev-parse", name]).stdout);
    creates_only_the_immutable_config_ref(|| open_git(&path));
    assert!(Store::open(open_git(&path)).is_ok());
    let after = names.map(|name| fixture.git(&path, &["rev-parse", name]).stdout);
    assert_eq!(before, after);
}

#[test]
fn git_initializes_only_config() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    creates_only_the_immutable_config_ref(|| open_git(&repo));
    let refname = DATA_REF;
    assert_eq!(
        fixture
            .git(&repo, &["ls-tree", refname, "--name-only"])
            .stdout,
        b"config.json\n"
    );
    assert_eq!(
        fixture.git(&repo, &["rev-list", "--count", refname]).stdout,
        b"1\n"
    );
}
