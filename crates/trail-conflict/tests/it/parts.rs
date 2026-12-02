//! The parts that a merge examines (spec 12.3).

use crate::scene::Scene;

#[test]
fn a_part_that_only_one_side_touched_is_not_examined() {
    let mut scene = Scene::new();
    let a = scene.status(2, r#""doing""#, &[]);
    let b = scene.status(2, r#""done""#, &[]);
    let c = scene.write(2, trail_op::OpKind::SetBody, r#"{"body":"c"}"#, &[]);

    // Both status writes arrived on one side.
    assert_eq!(scene.merge(&[a, b], &[c]).unwrap(), []);
}

#[test]
fn a_conflict_that_names_a_part_touches_it() {
    let mut scene = Scene::new();
    let a = scene.status(2, r#""doing""#, &[]);
    let b = scene.status(2, r#""done""#, &[]);
    let noted = scene.review_conflict(3, &[a]);

    let appended = scene.merge(&[a, noted], &[b]).unwrap();
    let only_noted = scene.merge(&[noted], &[b]).unwrap();

    assert_eq!(appended.len(), 1);
    assert_eq!(only_noted, appended);
}
