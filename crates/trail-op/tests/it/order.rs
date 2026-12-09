use trail_op::{OrderedRecords, Record, RecordOrderError};

use crate::support::Members;

fn at(lamport: u64, time: u8) -> Record {
    let members = Members::task_create()
        .set("lamport", lamport.to_string())
        .set("nonce", r#""00000000000000000000000000""#)
        .set("ts", time.to_string());
    Record::parse(&members.bytes()).unwrap()
}

#[test]
fn ordered_records_sort_by_time_then_id() {
    let [same_time_a, same_time_b, last] = [at(2, 1), at(2, 2), at(3, 3)];
    let mut tied = [same_time_a, same_time_b];
    tied.sort_by_key(Record::id);
    let [first, second] = tied;

    let ordered = OrderedRecords::new([last.clone(), second.clone(), first.clone()]).unwrap();

    assert_eq!(
        ordered.iter().map(Record::id).collect::<Vec<_>>(),
        [first.id(), second.id(), last.id()]
    );
}

#[test]
fn arbitrary_records_cannot_prove_order_if_they_repeat_a_change() {
    let repeated = at(2, 1);
    let id = repeated.id();
    let ordered = OrderedRecords::new([repeated.clone(), at(2, 2), repeated]);

    assert_eq!(ordered, Err(RecordOrderError::Duplicate(id)));
}
