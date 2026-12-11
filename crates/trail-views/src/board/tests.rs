#![allow(clippy::unwrap_used)]

use trail_backend_gix::CommitMeta;
use trail_testkit::GixFixture;

use super::*;

const META: CommitMeta<'static> = CommitMeta {
    name: "Cache test",
    email: "cache@test.example",
    seconds: 0,
    message: "Create the fixture",
};

fn store(repo: &GixFixture) -> Store {
    Store::init(repo.open(), &META, |_| {}).unwrap()
}

fn no_wait(progress: &dyn Display) {
    panic!("a current read tried to acquire the lock: {progress}");
}

fn no_warning(warning: &Warning) {
    panic!("{warning:?}");
}

#[test]
fn a_current_cache_reads_the_pinned_tip_without_taking_the_writer_lock() {
    let repo = GixFixture::new();
    let store = store(&repo);
    let schema = Schema::format_1();
    let lock = store.lock(no_wait).unwrap();
    Cache::rebuild(&lock, &schema, no_warning).unwrap();
    let expected = lock.head().unwrap();

    let actual = PinnedBoard::read(&store, &schema, no_wait, no_warning, |board| {
        Ok((board.tip(), board.tree()))
    })
    .unwrap();

    assert_eq!(actual, (expected.tip(), expected.tree()));
}

#[test]
fn a_cache_miss_publishes_the_checked_root_before_the_query() {
    let repo = GixFixture::new();
    let store = store(&repo);
    let schema = Schema::format_1();
    let head = store.head().unwrap();
    assert!(Cache::open(&head, &schema).is_none());

    let actual = PinnedBoard::read(&store, &schema, no_wait, no_warning, |board| {
        assert!(Cache::open(&head, &schema).is_some());
        Ok(board.tree())
    })
    .unwrap();

    assert_eq!(actual, head.tree());
}

#[test]
fn a_doubtful_read_gets_exactly_one_retry() {
    let repo = GixFixture::new();
    let store = store(&repo);
    let schema = Schema::format_1();
    let mut calls = 0;

    let result = PinnedBoard::read(&store, &schema, no_wait, no_warning, |_| {
        calls += 1;
        Err::<(), _>(trail_cache::Doubt.into())
    });

    assert_eq!(calls, 2);
    assert!(matches!(result, Err(Error::CacheDoubt(_))));
}

#[test]
fn a_miss_reuses_a_cache_saved_while_the_reader_waits() {
    use std::{cell::RefCell, fs::File, os::unix::fs::MetadataExt};

    let repo = GixFixture::new();
    let store = store(&repo);
    let schema = Schema::format_1();
    let writer = RefCell::new(Some(store.lock(no_wait).unwrap()));
    let root = store.head().unwrap().cache_dir().join("root");
    let saved = RefCell::new(None);

    PinnedBoard::read(
        &store,
        &schema,
        |_| {
            if let Some(lock) = writer.borrow_mut().take() {
                Cache::rebuild(&lock, &schema, no_warning).unwrap();
                saved.replace(Some(File::open(&root).unwrap()));
            }
        },
        no_warning,
        |_| Ok(()),
    )
    .unwrap();

    let saved_ino = saved.into_inner().unwrap().metadata().unwrap().ino();
    assert_eq!(std::fs::metadata(root).unwrap().ino(), saved_ino);
}

#[test]
fn an_error_other_than_doubt_is_not_retried() {
    let repo = GixFixture::new();
    let store = store(&repo);
    let schema = Schema::format_1();
    let mut calls = 0;

    let result = PinnedBoard::read(&store, &schema, no_wait, no_warning, |_| {
        calls += 1;
        Err::<(), _>(trail_keys::ResolveError::NotFound("APP-missing".into()).into())
    });

    assert_eq!(calls, 1);
    assert!(matches!(result, Err(Error::Resolve(_))));
}

#[test]
fn a_damaged_body_is_rebuilt_without_publishing_a_partial_result() {
    let repo = GixFixture::new();
    let store = store(&repo);
    let schema = Schema::format_1();
    let id = add_project(&repo);
    PinnedBoard::read(&store, &schema, no_wait, no_warning, |_| Ok(())).unwrap();
    let path = store.head().unwrap().cache_dir().join("bodies");
    let mut bytes = std::fs::read(&path).unwrap();
    let last = bytes.last_mut().unwrap();
    *last ^= 1;
    std::fs::write(path, bytes).unwrap();
    let mut calls = 0;

    let body = PinnedBoard::read(&store, &schema, no_wait, no_warning, |board| {
        calls += 1;
        Ok(board.cache.body(id)?)
    })
    .unwrap();

    assert_eq!(calls, 2);
    assert_eq!(body.as_deref(), Some("Details"));
}

#[test]
fn a_stale_cache_follows_a_ref_move_in_both_directions() {
    use trail_backend_gix::Swap;

    let repo = GixFixture::new();
    let store = store(&repo);
    let schema = Schema::format_1();
    let base = store.tip().unwrap();
    PinnedBoard::read(&store, &schema, no_wait, no_warning, |_| Ok(())).unwrap();
    let id = add_project(&repo);
    let read = || {
        PinnedBoard::read(&store, &schema, no_wait, no_warning, |board| {
            assert_eq!(board.head.tree(), board.cache.tree());
            Ok(board.cache.body(id)?)
        })
    };
    assert_eq!(read().unwrap().as_deref(), Some("Details"));
    let later = store.tip().unwrap();
    let git = repo.open();
    {
        let guard = git.lock(no_wait).unwrap();
        assert_eq!(
            git.compare_and_swap(&guard, Some(later), base).unwrap(),
            Swap::Moved
        );
    }

    assert_eq!(read().unwrap(), None);
}

fn add_project(repo: &GixFixture) -> trail_id::EntityId {
    let create = trail_op::Record::parse(br#"{"author":"0000000000000000000000000000000000000000000000000000","lamport":1,"nonce":"00000000000000000000000000","op":"create","payload":{"body":"Details","fields":{"key":"APP","name":"App"}},"source":"command","ts":1,"type":"project","v":1}"#).unwrap();
    let entity = create.entity();
    trail_testkit::append_records(|| repo.open(), &[create]);
    entity
}
