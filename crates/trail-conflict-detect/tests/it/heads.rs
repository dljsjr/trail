//! Heads, base, and simplification (spec 12.4).

use trail_conflict_detect::Error;
use trail_op::OpKind;
use trail_payload::{Assignment, Part, Payload, Resolution, Resolve};

use crate::scene::{Scene, conflict_of, id, payload, sorted};

#[test]
fn a_part_whose_writes_are_ordered_has_one_head() {
    let mut scene = Scene::new();
    let noted = scene.review_conflict(2, &[]);
    let a = scene.status(2, r#""doing""#, &[]);
    let b = scene.status(3, r#""done""#, &[a]);

    assert_eq!(scene.merge(&[noted], &[a, b]).unwrap(), []);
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

    let [resolve] = appended.as_slice() else {
        panic!("{appended:?}");
    };
    let (entity, parents) = (scene.entity(), sorted(&[back, done]));
    assert_eq!(
        String::from_utf8(resolve.as_bytes().to_vec()).unwrap(),
        format!(
            r#"{{"entity":"{entity}","lamport":4,"op":"resolve","payload":{{"parents":["{}","{}"],"targets":[{{"entity":"{entity}","part":"field:status"}}],"value":"done"}},"source":"merge","ts":3000,"type":"task","v":1}}"#,
            parents[0], parents[1]
        )
    );
}

#[test]
fn a_side_that_the_projection_already_shows_needs_no_resolve() {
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

    let [resolve] = appended.as_slice() else {
        panic!("{appended:?}");
    };
    assert!(
        matches!(
            payload(resolve),
            Payload::Resolve(Resolve {
                resolution: Resolution::Sets {
                    assignment: Assignment::Relation { held: true, .. },
                    ..
                },
                ..
            })
        ),
        "{resolve:?}"
    );
}

#[test]
fn the_body_and_the_placement_conflict_like_fields() {
    let mut scene = Scene::new();
    let body = |scene: &mut Scene, text: &str| {
        scene.write(2, OpKind::SetBody, &format!(r#"{{"body":"{text}"}}"#), &[])
    };
    let place = |scene: &mut Scene, kind: &str| {
        let payload = format!(
            r#"{{"placement":{{"kind":"{kind}","parent":null,"project":"{}"}}}}"#,
            id(1)
        );
        scene.write(2, OpKind::Move, &payload, &[])
    };
    let (a, b) = (body(&mut scene, "a"), body(&mut scene, "b"));
    let (c, d) = (place(&mut scene, "BUG"), place(&mut scene, "SPIKE"));

    let appended = scene.merge(&[a, c], &[b, d]).unwrap();

    let targets: Vec<Part> = appended
        .iter()
        .map(|record| match payload(record) {
            Payload::Conflict(conflict) => conflict.targets[0].part.clone(),
            other => panic!("not a conflict: {other:?}"),
        })
        .collect();
    assert_eq!(targets, [Part::Body, Part::Placement]);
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
