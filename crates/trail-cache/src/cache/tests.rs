#![allow(clippy::unwrap_used)]

use trail_backend_gix::CommitMeta;
use trail_op::Record;
use trail_store::Store;
use trail_testkit::{GixFixture, append_records};

use super::*;

const META: CommitMeta<'static> = CommitMeta {
    name: "Cache Test",
    email: "cache@test.example",
    seconds: 0,
    message: "Build cache fixture",
};

fn project() -> Record {
    Record::parse(br#"{"author":"0000000000000000000000000000000000000000000000000000","lamport":1,"nonce":"00000000000000000000000000","op":"create","payload":{"body":"Project body","fields":{"key":"APP","name":"Application"}},"source":"command","ts":1,"type":"project","v":1}"#).unwrap()
}

#[test]
fn a_rebuilt_cache_reopens_with_the_same_rows_and_bodies() {
    let schema = Schema::format_1();
    let repo = GixFixture::new();
    let store = Store::init(repo.open(), &META, |_| {}, &mut ()).unwrap();
    let create = project();
    let id = create.entity();
    append_records(|| repo.open(), &[create]);
    let _lock = store.lock(|_| {}).unwrap();
    let head = store.head().unwrap();
    assert!(Cache::open(&head, &schema).is_none());

    let built = Cache::rebuild(&head, &schema, |warning| panic!("{warning:?}")).unwrap();

    let reopened = Cache::open(&head, &schema).unwrap();
    assert!(built.row(id).unwrap().is_some());
    assert_eq!(reopened.row(id).unwrap(), built.row(id).unwrap());
    assert_eq!(reopened.body(id).unwrap().as_deref(), Some("Project body"));
}
