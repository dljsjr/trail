//! Closing stale observations (spec 12.6 item 3).

use trail_id::OpId;
use trail_op::Record;
use trail_payload::{Payload, Resolution, Resolve, Target};

use crate::scene::{Scene, conflict_of, payload, sorted};

/// The statuses `doing` and `done`, written concurrently, and the conflict
/// that a merge observed between them.
fn observed(scene: &mut Scene) -> (OpId, OpId, OpId) {
    let a = scene.status(2, r#""doing""#, &[]);
    let b = scene.status(2, r#""done""#, &[]);
    let conflict = scene.merge(&[a], &[b]).unwrap().remove(0);
    let conflict = scene.add(conflict, &[a, b]);
    (a, b, conflict)
}

fn status_of(scene: &Scene) -> Target {
    Target {
        entity: scene.entity(),
        part: "field:status".parse().unwrap(),
    }
}

/// The parents of `record`, a resolve without a value that closes
/// `conflicts`.
fn closing(scene: &Scene, record: &Record, conflicts: &[OpId]) -> Vec<OpId> {
    assert_eq!(record.resolves(), sorted(conflicts));
    match payload(record) {
        Payload::Resolve(Resolve {
            parents,
            resolution: Resolution::Closes(targets),
        }) => {
            assert_eq!(targets, [status_of(scene)]);
            parents
        }
        other => panic!("not a resolve without a value: {other:?}"),
    }
}

#[test]
fn a_write_that_supersedes_one_side_closes_the_old_observation_beside_the_new_one() {
    let mut scene = Scene::new();
    let (a, b, old) = observed(&mut scene);
    let newer = scene.status(3, r#""review""#, &[a]);

    let appended = scene.merge(&[b, old], &[newer]).unwrap();

    let [conflict, resolve] = appended.as_slice() else {
        panic!("{appended:?}");
    };
    assert_eq!(
        conflict_of(std::slice::from_ref(conflict)),
        (sorted(&[b, newer]), scene.create)
    );
    assert_eq!(closing(&scene, resolve, &[old]), sorted(&[b, newer]));
    // One more than the highest of the heads and the closed conflict.
    assert_eq!(resolve.lamport(), 4);
}

#[test]
fn the_resolve_that_gives_a_value_also_closes_stale_observations() {
    let mut scene = Scene::new();
    let (a, b, old) = observed(&mut scene);
    // Back to the base, and last in log order.
    let back = scene.status(3, r#""todo""#, &[a]);

    let appended = scene.merge(&[b, old], &[back]).unwrap();

    let [resolve] = appended.as_slice() else {
        panic!("{appended:?}");
    };
    assert_eq!(resolve.resolves(), [old]);
    assert!(
        matches!(
            payload(resolve),
            Payload::Resolve(Resolve {
                resolution: Resolution::Sets { .. },
                ..
            })
        ),
        "{resolve:?}"
    );
}

#[test]
fn a_write_that_saw_both_sides_but_not_the_conflict_closes_it() {
    let mut scene = Scene::new();
    let (a, b, old) = observed(&mut scene);
    let later = scene.status(3, r#""review""#, &[a, b]);

    let appended = scene.merge(&[old], &[later]).unwrap();

    let [resolve] = appended.as_slice() else {
        panic!("{appended:?}");
    };
    assert_eq!(closing(&scene, resolve, &[old]), [later]);
}

#[test]
fn a_conflict_whose_base_a_side_never_saw_is_closed() {
    let mut scene = Scene::new();
    let first = scene.status(2, r#""done""#, &[]);
    let back = scene.status(3, r#""todo""#, &[first]);
    let doing = scene.status(3, r#""doing""#, &[first]);
    let old = scene.merge(&[back], &[doing]).unwrap().remove(0);
    assert_eq!(conflict_of(std::slice::from_ref(&old)).1, first);
    let old = scene.add(old, &[back, doing]);
    // This side reached `todo` without seeing `first`, and neither parent of
    // the conflict precedes it.
    let other = scene.status(2, r#""doing""#, &[]);
    let also_back = scene.status(3, r#""todo""#, &[other]);

    let appended = scene
        .merge(&[back, doing, old], &[other, also_back])
        .unwrap();

    let [resolve] = appended.as_slice() else {
        panic!("{appended:?}");
    };
    assert_eq!(resolve.resolves(), [old]);
}

#[test]
fn a_conflict_whose_parents_only_became_ordered_among_themselves_stays_open() {
    let mut scene = Scene::new();
    let (a, b, old) = observed(&mut scene);
    // A squash orders the operations by their places in the log.
    let log = scene.log();
    let mut ordered = log
        .entries()
        .iter()
        .map(|entry| entry.record().id())
        .filter(|id| [a, b].contains(id));
    let [earlier, later] = [(); 2].map(|()| ordered.next().unwrap());
    scene.past.0.get_mut(&later).unwrap().insert(earlier);

    assert_eq!(scene.merge(&[old], &[b]).unwrap(), []);
}
