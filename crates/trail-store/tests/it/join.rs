use std::cell::RefCell;

use trail_backend_gix::{BLOB_MODE, Commit, Entry, Git, Swap};
use trail_layout::DATA_REF;
use trail_object_id::ObjectId;
use trail_store::{Error, Opened, Store};
use trail_testkit::{Fixture, GixFixture};

use crate::{GOOD_CONFIG, META, UncheckedMerge, open_git};

#[test]
fn joining_adopts_the_exact_validated_config_commit() {
    let repo = GixFixture::new();
    let backend = repo.open();
    let tip = candidate(&backend, GOOD_CONFIG);
    let opened = Store::open_or_join(
        backend,
        &"fork".parse().unwrap(),
        Some(tip),
        |_| {},
        &mut UncheckedMerge,
        &mut Default::default(),
    )
    .unwrap();

    let Opened::Joined(joined) = opened else {
        panic!("expected an adoption");
    };
    assert_eq!(joined.store().tip().unwrap(), tip);
}

#[test]
fn joining_does_not_adopt_a_config_this_version_cannot_read() {
    let repo = GixFixture::new();
    let backend = repo.open();
    let bytes = std::str::from_utf8(GOOD_CONFIG)
        .unwrap()
        .replace("\"format\":1", "\"format\":2");
    let tip = candidate(&backend, bytes.as_bytes());
    let result = Store::open_or_join(
        repo.open(),
        &"fork".parse().unwrap(),
        Some(tip),
        |_| {},
        &mut UncheckedMerge,
        &mut Default::default(),
    );

    assert!(matches!(result, Err(Error::NewerConfig(2))));
    assert_eq!(backend.tip().unwrap(), None);
}

#[test]
fn neither_side_holding_trail_data_names_the_requested_remote() {
    let repo = GixFixture::new();
    let backend = repo.open();
    let result = Store::open_or_join(
        repo.open(),
        &"fork".parse().unwrap(),
        None,
        |_| {},
        &mut UncheckedMerge,
        &mut Default::default(),
    );

    let Some(error) = result.err() else {
        panic!("joined an empty remote");
    };
    assert_eq!(
        error.to_string(),
        "Neither this repository nor Git remote `fork` has Trail data"
    );
    assert_eq!(backend.tip().unwrap(), None);
}

#[test]
fn a_joiner_that_waited_accepts_the_same_config_and_refuses_a_different_one() {
    for same in [true, false] {
        let fixture = Fixture::new();
        let repo = fixture.git_repo("repo");
        let other = open_git(&repo);
        let remote = candidate(&other, GOOD_CONFIG);
        let different = std::str::from_utf8(GOOD_CONFIG)
            .unwrap()
            .replace("00000000000000000000000000", "10000000000000000000000000");
        let first = if same {
            remote
        } else {
            candidate(&other, different.as_bytes())
        };
        let waiting = RefCell::new(Some(other.lock(|_| {}).unwrap()));
        let backend = open_git(&repo);
        let name = "fork".parse().unwrap();
        let tracking = Some(remote);
        let result = Store::open_or_join(
            backend,
            &name,
            tracking,
            |_| {
                let guard = waiting.borrow_mut().take().unwrap();
                assert_eq!(
                    other.compare_and_swap(&guard, None, first).unwrap(),
                    Swap::Moved
                );
            },
            &mut UncheckedMerge,
            &mut Default::default(),
        );

        assert_eq!(other.tip().unwrap(), Some(first));
        let Opened::Existing(store) = result.unwrap() else {
            panic!("another writer already adopted");
        };
        assert_eq!(store.compare_config(&name, Some(remote)).is_ok(), same);
    }
}

#[test]
fn comparing_equal_tips_still_checks_the_configuration() {
    let repo = GixFixture::new();
    let backend = repo.open();
    let store = Store::init(repo.open(), &META, |_| {}, &mut ()).unwrap();
    let old = store.tip().unwrap();
    let newer = std::str::from_utf8(GOOD_CONFIG)
        .unwrap()
        .replace("\"format\":1", "\"format\":2");
    let same = candidate(&backend, newer.as_bytes());
    let guard = backend.lock(|_| {}).unwrap();
    assert_eq!(
        backend.compare_and_swap(&guard, Some(old), same).unwrap(),
        Swap::Moved
    );

    let permit = store.compare_config(&"fork".parse().unwrap(), Some(same));

    assert!(matches!(permit, Err(Error::NewerConfig(2))));
}

fn candidate(backend: &Git, bytes: &[u8]) -> ObjectId {
    let guard = backend.lock(|_| {}).unwrap();
    let id = backend.write_blob(&guard, bytes).unwrap();
    let tree = backend
        .write_tree(
            &guard,
            vec![Entry {
                name: trail_config::FILE_NAME.to_vec(),
                mode: BLOB_MODE,
                id,
            }],
        )
        .unwrap();
    backend
        .write_commit(
            &guard,
            Commit {
                tree,
                parents: vec![],
            },
            &META,
        )
        .unwrap()
}

/// A fetch without a sync leaves tracking refs and no local config, which stops
/// `open` but must not stop the sync that joins.
#[test]
fn git_joins_in_the_state_that_open_refuses() {
    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    Store::init(open_git(&path), &META, |_| {}, &mut ()).unwrap();
    let config = open_git(&path).tip().unwrap().unwrap();
    let local = DATA_REF;
    fixture.git(
        &path,
        &["update-ref", "refs/trail-remotes/origin/data", local],
    );
    fixture.git(&path, &["update-ref", "-d", local]);
    let origin = "origin".parse().unwrap();
    assert!(matches!(
        Store::open(open_git(&path)),
        Err(Error::TrackedStore { .. })
    ));
    let tracking = open_git(&path).tracking_tip(&origin).unwrap();

    let opened = Store::open_or_join(
        open_git(&path),
        &origin,
        tracking,
        |_| {},
        &mut UncheckedMerge,
        &mut Default::default(),
    )
    .unwrap();

    assert!(matches!(opened, Opened::Joined(_)));
    assert_eq!(open_git(&path).tip().unwrap(), Some(config));
}
