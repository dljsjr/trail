//! Heads, base, and simplification (spec 12.4).

use trail_conflict_detect::Error;
use trail_id::OpId;
use trail_jcs::Value;
use trail_op::{EntityType, OpKind, Operation, OperationData, Origin, Subject};
use trail_payload::{Part, Payload, encode_set_field};

use crate::scene::{Scene, conflict_of, id, payload, sorted};

#[test]
fn a_part_whose_writes_are_ordered_has_one_head() {
    let mut scene = Scene::new();
    let a = scene.status(2, r#""doing""#, &[]);
    let b = scene.status(3, r#""done""#, &[a]);

    assert_eq!(scene.merge(&[a], &[b]).unwrap(), []);
}

#[test]
fn every_head_is_a_parent_of_the_one_conflict() {
    let mut scene = Scene::new();
    let a = scene.status(2, r#""doing""#, &[]);
    let b = scene.status(2, r#""done""#, &[]);
    let c = scene.status(2, r#""review""#, &[]);

    let appended = scene.merge(&[a, b], &[c]).unwrap();

    assert_eq!(conflict_of(&appended), (sorted(&[a, b, c]), scene.create));
}

#[test]
fn the_base_is_the_latest_operation_on_the_part_that_every_head_follows() {
    let mut scene = Scene::new();
    let x = scene.status(2, r#""doing""#, &[]);
    let y = scene.status(3, r#""review""#, &[x]);
    // Later in log order than `y`, but `b` didn't see it.
    let z = scene.status(4, r#""blocked""#, &[y]);
    let a = scene.status(5, r#""done""#, &[z]);
    let b = scene.status(4, r#""todo""#, &[y]);

    let appended = scene.merge(&[a], &[b]).unwrap();

    assert_eq!(conflict_of(&appended), (sorted(&[a, b]), y));
}

#[test]
fn heads_whose_values_have_the_same_canonical_bytes_count_once() {
    let mut scene = Scene::new();
    let set = |scene: &mut Scene, value: &str| {
        let payload = format!(r#"{{"field":"estimate","value":{value}}}"#);
        scene.write(2, OpKind::SetField, &payload, &[])
    };
    let a = set(&mut scene, "1");
    let b = set(&mut scene, "1.0");

    assert_eq!(scene.merge(&[a], &[b]).unwrap(), []);
}

#[test]
fn a_side_that_went_back_to_the_base_leaves_the_other_side_to_win() {
    let mut scene = Scene::new();
    let doing = scene.status(2, r#""doing""#, &[]);
    // Last in log order, so the projection would show it.
    let back = scene.status(3, r#""todo""#, &[doing]);
    let done = scene.status(2, r#""done""#, &[]);

    let appended = scene.merge(&[doing, back], &[done]).unwrap();

    let [set] = appended.as_slice() else {
        panic!("{appended:?}");
    };
    let entity = scene.entity();
    assert_eq!(
        std::str::from_utf8(set.as_bytes()).unwrap(),
        format!(
            r#"{{"entity":"{entity}","lamport":4,"op":"set_field","payload":{{"field":"status","value":"done"}},"source":"merge","ts":3000,"type":"task","v":1}}"#,
        )
    );
}

#[test]
fn a_clean_merge_to_no_value_appends_an_unset_field() {
    let mut scene = Scene::new();
    let value = r#"{"field":"estimate","value":1}"#;
    let base = scene.write(2, OpKind::SetField, value, &[]);
    let unset = scene.write(3, OpKind::UnsetField, r#"{"field":"estimate"}"#, &[base]);
    let same = scene.write(4, OpKind::SetField, value, &[base]);

    let appended = scene.merge(&[unset], &[same]).unwrap();

    let [setter] = appended.as_slice() else {
        panic!("{appended:?}");
    };
    assert_eq!(
        payload(setter),
        Payload::UnsetField {
            field: "estimate".parse().unwrap()
        }
    );
    assert_eq!(setter.lamport(), 5);
}

#[test]
fn a_clean_merge_to_a_removed_relation_appends_remove_relation() {
    let mut scene = Scene::new();
    let relation = format!(r#"{{"relation":"related","peer":"{}"}}"#, id(7));
    let base = scene.write(2, OpKind::AddRelation, &relation, &[]);
    let remove = scene.write(3, OpKind::RemoveRelation, &relation, &[base]);
    let same = scene.write(4, OpKind::AddRelation, &relation, &[base]);

    let appended = scene.merge(&[remove], &[same]).unwrap();

    let [setter] = appended.as_slice() else {
        panic!("{appended:?}");
    };
    assert!(
        matches!(payload(setter), Payload::RemoveRelation(_)),
        "{setter:?}"
    );
}

#[test]
fn a_clean_merge_to_new_body_text_appends_set_body() {
    let mut scene = Scene::new();
    let write = scene.write(2, OpKind::SetBody, r#"{"body":"New body"}"#, &[]);
    let same = scene.write(3, OpKind::SetBody, r#"{"body":""}"#, &[]);

    let appended = scene.merge(&[write], &[same]).unwrap();

    let [setter] = appended.as_slice() else {
        panic!("{appended:?}");
    };
    assert_eq!(payload(setter), Payload::SetBody("New body".to_owned()));
}

#[test]
fn a_side_that_the_projection_already_shows_needs_no_setter() {
    let mut scene = Scene::new();
    let doing = scene.status(2, r#""doing""#, &[]);
    let back = scene.status(3, r#""todo""#, &[doing]);
    let done = scene.status(4, r#""done""#, &[]);

    assert_eq!(scene.merge(&[doing, back], &[done]).unwrap(), []);
}

#[test]
fn a_relation_that_one_side_adds_and_the_other_removes_never_conflicts() {
    let mut scene = Scene::new();
    let relation = format!(r#"{{"relation":"related","peer":"{}"}}"#, id(7));
    let add = scene.write(2, OpKind::AddRelation, &relation, &[]);
    // Later in log order, so the projection would lose the addition.
    let remove = scene.write(3, OpKind::RemoveRelation, &relation, &[]);

    let appended = scene.merge(&[add], &[remove]).unwrap();

    let [set] = appended.as_slice() else {
        panic!("{appended:?}");
    };
    assert!(matches!(payload(set), Payload::AddRelation(_)), "{set:?}");
}

#[test]
fn the_body_conflicts_like_a_field() {
    let mut scene = Scene::new();
    let body = |scene: &mut Scene, text: &str| {
        scene.write(2, OpKind::SetBody, &format!(r#"{{"body":"{text}"}}"#), &[])
    };
    let (a, b) = (body(&mut scene, "a"), body(&mut scene, "b"));

    let appended = scene.merge(&[a], &[b]).unwrap();

    let targets: Vec<Part> = appended
        .iter()
        .map(|record| match payload(record) {
            Payload::Conflict(conflict) => Part::from(&conflict.part),
            other => panic!("not a conflict: {other:?}"),
        })
        .collect();
    assert_eq!(targets, [Part::Body]);
}

#[test]
fn heads_follow_causality_even_where_it_contradicts_log_order() {
    // A history that something rewrote can hold, before an operation in log
    // order, one that causally follows it.
    let mut scene = Scene::new();
    let late = scene.status(5, r#""doing""#, &[]);
    let early = scene.status(2, r#""done""#, &[late]);
    let other = scene.status(2, r#""review""#, &[]);

    let appended = scene.merge(&[late, early], &[other]).unwrap();

    assert_eq!(
        conflict_of(&appended),
        (sorted(&[early, other]), scene.create)
    );
}

#[test]
fn a_causality_that_gives_a_part_no_base_is_an_internal_error() {
    let mut scene = Scene::new();
    let a = scene.status(2, r#""doing""#, &[]);
    let b = scene.status(2, r#""done""#, &[]);
    // Not even the create precedes the writes.
    for past in scene.past.0.values_mut() {
        past.clear();
    }

    let error = scene.merge(&[a], &[b]).unwrap_err();

    assert!(
        matches!(
            &error,
            Error::NoBase {
                part: Part::Field(_),
                ..
            }
        ),
        "{error:?}"
    );
}

/// The status `value`, as a merge in another clone gave it after it saw
/// `parents`.
fn merge_made_status(scene: &mut Scene, value: &str, lamport: u64, parents: &[OpId]) -> OpId {
    let payload = encode_set_field("status".parse().unwrap(), Value::String(value.into())).unwrap();
    let record = Operation::new(
        EntityType::Task,
        OpKind::SetField,
        Subject::Change(scene.entity()),
        Origin::Merge,
        OperationData {
            lamport: lamport.try_into().unwrap(),
            resolves: Default::default(),
            ts: (lamport * 1000).try_into().unwrap(),
            payload,
        },
    )
    .unwrap()
    .encode()
    .unwrap();
    scene.add(record, parents)
}

fn gives_status(value: &str) -> Payload {
    Payload::SetField {
        field: "status".parse().unwrap(),
        value: Value::String(value.into()),
    }
}

#[test]
fn a_write_that_a_merge_made_value_sorts_after_is_given_again() {
    let mut scene = Scene::new();
    let doing = scene.status(2, r#""doing""#, &[]);
    // Another clone's merge set the status after more merge-made operations
    // than the next writer saw.
    let again = merge_made_status(&mut scene, "doing", 5, &[doing]);
    let review = scene.status(3, r#""review""#, &[doing]);

    let appended = scene.merge(&[again], &[review]).unwrap();

    let [resolve] = appended.as_slice() else {
        panic!("{appended:?}");
    };
    assert_eq!(payload(resolve), gives_status("review"));
    // After the merge-made value, so that the part shows this one.
    assert_eq!(resolve.lamport(), 6);
}

#[test]
fn a_part_whose_sides_all_went_back_shows_the_base_again() {
    let mut scene = Scene::new();
    let done = scene.status(2, r#""done""#, &[]);
    let doing = scene.status(2, r#""doing""#, &[]);
    let back = scene.status(3, r#""todo""#, &[doing]);
    // Only one side has gone back, so the merge gives `done`.
    let given = scene.merge(&[done], &[doing, back]).unwrap().remove(0);
    let given = scene.add(given, &[done, back]);
    let undone = scene.status(3, r#""todo""#, &[done]);

    let appended = scene.merge(&[undone], &[doing, back, given]).unwrap();

    let [resolve] = appended.as_slice() else {
        panic!("{appended:?}");
    };
    assert_eq!(payload(resolve), gives_status("todo"));
    assert_eq!(resolve.lamport(), 5);
}

#[test]
fn a_merge_made_value_for_a_part_that_nobody_wrote_is_refused() {
    let mut scene = Scene::new();
    let create = scene.create;
    let [one, other] =
        ["done", "doing"].map(|value| merge_made_status(&mut scene, value, 2, &[create]));

    let error = scene.merge(&[one], &[other]).unwrap_err();

    assert!(
        matches!(
            &error,
            Error::UnwrittenMergeValue { entity, part: Part::Field(_) } if *entity == scene.entity()
        ),
        "{error:?}"
    );
}
