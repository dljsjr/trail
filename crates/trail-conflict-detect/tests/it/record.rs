//! The bytes of the operations that a merge appends (spec 12.5, 12.6).

use crate::scene::Scene;

#[test]
fn two_concurrent_values_of_a_part_append_one_content_addressed_conflict() {
    let mut scene = Scene::new();
    let a = scene.status(2, r#""doing""#, &[]);
    let b = scene.status(3, r#""done""#, &[]);

    let appended = scene.merge(&[a], &[b]).unwrap();

    let mut parents = [a.to_string(), b.to_string()];
    parents.sort();
    let [first, second] = parents;
    let (entity, create) = (scene.entity(), scene.create);
    let [conflict] = appended.as_slice() else {
        panic!("{appended:?}");
    };
    assert_eq!(
        String::from_utf8(conflict.as_bytes().to_vec()).unwrap(),
        format!(
            r#"{{"entity":"{entity}","lamport":4,"op":"conflict","payload":{{"kind":"concurrent","metadata":{{"base":"{create}"}},"parents":["{first}","{second}"],"targets":[{{"entity":"{entity}","part":"field:status"}}]}},"source":"merge","ts":3000,"type":"task","v":1}}"#
        )
    );
}

#[test]
fn an_observation_that_the_log_already_holds_is_not_appended_again() {
    let mut scene = Scene::new();
    let a = scene.status(2, r#""doing""#, &[]);
    let b = scene.status(2, r#""done""#, &[]);
    let observed = scene.merge(&[a], &[b]).unwrap().remove(0);
    let conflict = scene.add(observed, &[a, b]);
    let noted = scene.review_conflict(3, &[a]);

    let appended = scene.merge(&[conflict], &[noted]).unwrap();

    assert_eq!(appended, []);
}
