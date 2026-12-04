//! The parts that a merge examines: those that both sides touched, because a
//! part that only one side touched can't gain a second head.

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
    let recorded = scene.merge(&[a], &[b]).unwrap().remove(0);
    let observed = scene.add(recorded, &[a, b]);
    let c = scene.status(2, r#""review""#, &[]);

    let appended = scene.merge(&[observed], &[c]).unwrap();

    assert_eq!(appended.len(), 1);
    let (parents, base) = crate::scene::conflict_of(&appended);
    assert_eq!(parents, crate::scene::sorted(&[a, b, c]));
    assert_eq!(base, scene.create);
}
