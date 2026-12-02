use std::cell::RefCell;

use trail_backend::{BLOB_MODE, Backend, Commit, Entry, Swap, TrackingTips};
use trail_backend_mem::Mem;
use trail_config::{Config, ConfigMismatch};
use trail_layout::StoreRef;
use trail_store::{Error, Store};

use trail_testkit::Fixture;

use crate::{GOOD_CONFIG, META, Observer, open_git, raw_ref};

#[test]
fn joining_adopts_the_exact_validated_config_commit() {
    let backend = Mem::default();
    let tip = candidate(&backend, GOOD_CONFIG);
    let mut observer = Observer(Vec::new());
    let tracking = tracking_config(tip);

    let (store, joined) = Store::open_or_join(
        backend,
        &"fork".parse().unwrap(),
        &tracking,
        |_| {},
        &mut observer,
    )
    .unwrap();

    assert!(joined);
    assert_eq!(store.tip(StoreRef::Config).unwrap(), Some(tip));
    assert_eq!(store.config(), Config::parse(GOOD_CONFIG).unwrap());
    assert_eq!(observer.0, [(StoreRef::Config, None, tip, None)]);
}

#[test]
fn joining_refuses_to_claim_a_local_ref_without_its_config() {
    let backend = Mem::default();
    let tip = candidate(&backend, GOOD_CONFIG);
    let name = StoreRef::Entity(trail_op::EntityType::Task);
    let old = raw_ref(&backend, name, b"existing data", BLOB_MODE, false, vec![]);
    let tracking = tracking_config(tip);

    let result = Store::open_or_join(
        backend.clone(),
        &"fork".parse().unwrap(),
        &tracking,
        |_| {},
        &mut (),
    );

    assert!(matches!(result, Err(Error::OrphanedRefs { first, .. }) if first == name));
    assert_eq!(backend.tip(name).unwrap(), Some(old));
    assert_eq!(backend.tip(StoreRef::Config).unwrap(), None);
}

#[test]
fn joining_does_not_adopt_a_config_this_version_cannot_read() {
    let backend = Mem::default();
    let bytes = std::str::from_utf8(GOOD_CONFIG)
        .unwrap()
        .replace("\"format\":1", "\"format\":2");
    let tip = candidate(&backend, bytes.as_bytes());
    let tracking = tracking_config(tip);

    let result = Store::open_or_join(
        backend.clone(),
        &"fork".parse().unwrap(),
        &tracking,
        |_| {},
        &mut (),
    );

    assert!(matches!(result, Err(Error::NewerConfig(2))));
    assert_eq!(backend.tip(StoreRef::Config).unwrap(), None);
}

#[test]
fn neither_side_holding_trail_data_names_the_requested_remote() {
    let backend = Mem::default();
    let tracking = std::iter::empty().collect();

    let result = Store::open_or_join(
        backend.clone(),
        &"fork".parse().unwrap(),
        &tracking,
        |_| {},
        &mut (),
    );

    let Some(error) = result.err() else {
        panic!("joined an empty remote");
    };
    assert_eq!(
        error.to_string(),
        "Neither this repository nor Git remote `fork` has Trail data"
    );
    assert_eq!(backend.tip(StoreRef::Config).unwrap(), None);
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
            .replace("min_key_length\":4", "min_key_length\":5");
        let first = if same {
            remote
        } else {
            candidate(&other, different.as_bytes())
        };
        let waiting = RefCell::new(Some(other.lock(|_| {}).unwrap()));
        let backend = open_git(&repo);
        let name = "fork".parse().unwrap();
        let tracking = tracking_config(remote);
        let mut observer = Observer(Vec::new());

        let result = Store::open_or_join(
            backend,
            &name,
            &tracking,
            |_| {
                let guard = waiting.borrow_mut().take().unwrap();
                assert_eq!(
                    other
                        .compare_and_swap(&guard, StoreRef::Config, None, first)
                        .unwrap(),
                    Swap::Moved
                );
            },
            &mut observer,
        );

        assert!(observer.0.is_empty());
        assert_eq!(other.tip(StoreRef::Config).unwrap(), Some(first));
        if same {
            assert!(!result.unwrap().1);
        } else {
            assert!(matches!(
                result,
                Err(Error::ConfigMismatch {
                    source: ConfigMismatch::ForeignStore,
                    ..
                })
            ));
        }
    }
}

fn tracking_config<I>(id: I) -> TrackingTips<I> {
    [(b"config".to_vec(), id)].into_iter().collect()
}

fn candidate<B: Backend>(backend: &B, bytes: &[u8]) -> B::Id {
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
