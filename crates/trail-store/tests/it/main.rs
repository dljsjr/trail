mod added;
mod concurrent;
mod gc;
mod integration;
mod join;
mod messages;
mod snapshot;
mod transaction;

use std::path::Path;

use trail_backend::{BLOB_MODE, Backend, Commit, CommitMeta, Entry, Swap};
use trail_backend_gix::Git;
use trail_backend_mem::Mem;
use trail_config::MinKeyLength;
use trail_layout::StoreRef;
use trail_op::EntityType;
use trail_store::{Error, Movement, RefObserver, Store};
use trail_testkit::Fixture;

const GOOD_CONFIG: &[u8] =
    b"{\"format\":1,\"min_key_length\":4,\"store\":\"00000000000000000000000000\"}\n";

const META: CommitMeta<'static> = CommitMeta {
    name: "Store Writer",
    email: "writer@example.com",
    seconds: 100,
    message: "Initialize Trail\n",
};

/// Each movement, with the number of records of a write.
#[derive(Default)]
struct Observer<I>(Vec<(StoreRef, Option<I>, I, Option<usize>)>);

impl<I> RefObserver<I> for Observer<I> {
    fn moved(&mut self, name: StoreRef, old: Option<I>, new: I, movement: Movement<'_>) {
        let written = match movement {
            Movement::Write { appended } => Some(appended.len()),
            Movement::Moved => None,
        };
        self.0.push((name, old, new, written));
    }
}

fn open_git(path: &Path) -> Git {
    let checked = trail_repo_check::check(trail_discover::discover(path).unwrap()).unwrap();
    Git::open(
        &checked,
        trail_git_config::read(&checked).unwrap().durability,
    )
    .unwrap()
}

fn creates_only_the_immutable_config_ref<B: Backend>(fresh: impl Fn() -> B) {
    assert!(matches!(Store::open(fresh()), Err(Error::MissingConfig)));
    let mut observed = Observer(Vec::new());
    let store = Store::init(
        fresh(),
        MinKeyLength::default(),
        &META,
        |_| {},
        &mut observed,
    )
    .unwrap();
    let config = store.config();
    assert_eq!(config.min_key_length.get(), 4);
    let tip = store.tip(StoreRef::Config).unwrap().unwrap();
    assert_eq!(observed.0, [(StoreRef::Config, None, tip, None)]);
    for ty in [EntityType::Task, EntityType::Project, EntityType::Identity] {
        assert_eq!(store.tip(StoreRef::Entity(ty)).unwrap(), None);
    }
}

#[test]
fn mem_initializes_only_config() {
    creates_only_the_immutable_config_ref(Mem::default);
}

fn raw_ref<B: Backend>(
    backend: &B,
    name: StoreRef,
    bytes: &[u8],
    mode: u16,
    extra: bool,
    parents: Vec<B::Id>,
) -> B::Id {
    let guard = backend.lock(|_| {}).unwrap();
    let id = backend.write_blob(&guard, bytes).unwrap();
    let mut entries = vec![Entry {
        name: b"config.json".to_vec(),
        mode,
        id,
    }];
    if extra {
        entries.push(Entry {
            name: b"extra".to_vec(),
            mode,
            id,
        });
    }
    let tree = backend.write_tree(&guard, entries).unwrap();
    let commit = backend
        .write_commit(&guard, Commit { tree, parents }, &META)
        .unwrap();
    assert_eq!(
        backend
            .compare_and_swap(&guard, name, None, commit)
            .unwrap(),
        Swap::Moved
    );
    commit
}

fn refuses_to_claim_orphaned_entity_refs<B: Backend>(backend: B) {
    let name = StoreRef::Entity(EntityType::Task);
    raw_ref(&backend, name, b"content", BLOB_MODE, false, vec![]);
    let err = Store::init(backend, MinKeyLength::default(), &META, |_| {}, &mut ())
        .err()
        .unwrap();
    assert!(
        matches!(err, Error::OrphanedRefs { first, ref rest } if first == name && rest.is_empty()),
        "{err}"
    );
}

#[test]
fn mem_refuses_to_claim_orphaned_entity_refs() {
    refuses_to_claim_orphaned_entity_refs(Mem::default());
}

#[test]
fn git_refuses_to_claim_orphaned_entity_refs() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    refuses_to_claim_orphaned_entity_refs(open_git(&repo));
    assert_eq!(open_git(&repo).tip(StoreRef::Config).unwrap(), None);
}

fn refuses_invalid_config_commits<B: Backend>(fresh: impl Fn() -> B) {
    let good = GOOD_CONFIG;
    for (bytes, mode, extra) in [
        (good, 0o100755, false),
        (good, 0o100664, false),
        (good, BLOB_MODE, true),
        (&good[..good.len() - 1], BLOB_MODE, false),
        (&b"{\"extra\":true,\"format\":1,\"min_key_length\":4,\"store\":\"00000000000000000000000000\"}\n"[..], BLOB_MODE, false),
    ] {
        let backend = fresh();
        raw_ref(&backend, StoreRef::Config, bytes, mode, extra, vec![]);
        let error = Store::open(backend).err().unwrap();
        if mode != BLOB_MODE || extra {
            assert!(matches!(error, Error::ConfigTree { .. }), "{error}");
        } else {
            assert!(matches!(error, Error::ConfigBytes { .. }), "{error}");
        }
    }
    let backend = fresh();
    let parent = raw_ref(
        &backend,
        StoreRef::Entity(EntityType::Task),
        good,
        BLOB_MODE,
        false,
        vec![],
    );
    raw_ref(
        &backend,
        StoreRef::Config,
        good,
        BLOB_MODE,
        false,
        vec![parent],
    );
    assert!(matches!(Store::open(backend), Err(Error::ConfigParents(_))));
}

#[test]
fn a_config_from_a_newer_trail_is_newer_data_not_damage() {
    let backend = Mem::default();
    raw_ref(
        &backend,
        StoreRef::Config,
        b"{\"format\":2,\"min_key_length\":4,\"store\":\"00000000000000000000000000\"}\n",
        BLOB_MODE,
        false,
        vec![],
    );

    let error = Store::open(backend).err().unwrap();

    assert!(matches!(error, Error::NewerConfig(2)), "{error}");
}

#[test]
fn mem_refuses_invalid_config_commits() {
    refuses_invalid_config_commits(Mem::default);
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

fn refuses_reinitialization<B: Backend>(backend: B) -> B::Id {
    let tip = raw_ref(
        &backend,
        StoreRef::Config,
        GOOD_CONFIG,
        BLOB_MODE,
        false,
        vec![],
    );
    let mut observer = Observer(Vec::new());
    assert!(matches!(
        Store::init(
            backend,
            12.try_into().unwrap(),
            &META,
            |_| {},
            &mut observer
        ),
        Err(Error::AlreadyInitialized)
    ));
    assert!(observer.0.is_empty());
    tip
}

#[test]
fn mem_refuses_to_reinitialize_the_store() {
    refuses_reinitialization(Mem::default());
}

#[test]
fn git_refuses_to_reinitialize_the_store() {
    let fixture = Fixture::new();
    let path = fixture.bare_repo("repo");
    let tip = refuses_reinitialization(open_git(&path));
    let store = Store::open(open_git(&path)).unwrap();
    assert_eq!(store.tip(StoreRef::Config).unwrap(), Some(tip));
    assert_eq!(store.config().encode(), GOOD_CONFIG);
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
    let init = Store::init(
        open_git(&path),
        MinKeyLength::default(),
        &META,
        |_| {},
        &mut observer,
    )
    .err();
    assert!(observer.0.is_empty());
    assert_eq!(open_git(&path).tip(StoreRef::Config).unwrap(), None);
    [init, Store::open(open_git(&path)).err()]
}

#[test]
fn git_names_every_remote_whose_unjoined_data_stops_open_and_init() {
    let refs = [
        "refs/trail-remotes/upstream/config",
        "refs/trail-remotes/upstream/tasks",
        "refs/trail-remotes/fork/tasks",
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
        "refs/trail-remotes/@mirror/config",
        "refs/trail-remotes/origin/config",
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
    let name = "refs/trail-remotes/@mirror/config";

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
    let name = "refs/trail/reserved";
    fixture.git(&path, &["update-ref", name, "HEAD"]);
    let old = fixture.git(&path, &["rev-parse", name]).stdout;
    creates_only_the_immutable_config_ref(|| open_git(&path));
    assert!(Store::open(open_git(&path)).is_ok());
    assert_eq!(fixture.git(&path, &["rev-parse", name]).stdout, old);
}

#[test]
fn git_initializes_only_config() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    creates_only_the_immutable_config_ref(|| open_git(&repo));
    let refname = StoreRef::Config.as_str();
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
    let config = Store::open(open_git(&repo)).unwrap().config();
    assert_eq!(config.min_key_length.get(), 4);
}
