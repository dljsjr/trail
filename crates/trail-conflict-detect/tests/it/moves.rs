use trail_id::OpId;
use trail_log::{ConflictValues, Log};
use trail_op::{EntityType, OpKind, Record, Revision, Source};
use trail_payload::{Part, Payload};
use trail_testkit::projection::project;

use crate::scene::{Scene, id, payload};

fn moved(scene: &mut Scene, lamport: u64, parent: u8, saw: &[OpId]) -> OpId {
    scene.write(
        lamport,
        OpKind::Move,
        &format!(r#"{{"parent":"{}"}}"#, id(parent)),
        saw,
    )
}

fn check_revision(record: &Record, op: OpKind) {
    let parsed = Record::parse(record.as_bytes()).unwrap();
    assert_eq!(*parsed.operation().kind(), op);
    assert_eq!(parsed.operation().revision(), Revision::TaskChanges);
    assert_eq!(parsed.operation().origin().source(), Source::Merge);
}

#[test]
fn concurrent_moves_record_one_conflict_with_the_initial_parent_as_its_base() {
    let mut scene = Scene::new();
    let left = moved(&mut scene, 2, 4, &[]);
    let right = moved(&mut scene, 2, 5, &[]);

    let appended = scene.merge(&[left], &[right]).unwrap();

    assert_eq!(appended.len(), 1);
    check_revision(&appended[0], OpKind::Conflict);
    let log = Log::new(EntityType::Task, scene.records.into_iter().chain(appended)).unwrap();
    let projection = project(&log);
    let [open] = projection.open_conflicts.as_slice() else {
        panic!("expected one parent conflict")
    };
    let ConflictValues::Parent(values) = &open.values else {
        panic!("expected parent values")
    };
    assert_eq!(values.base, id(1).parse().unwrap());
    let sides: std::collections::BTreeSet<_> = values.sides.entries().map(|(_, id)| *id).collect();
    assert_eq!(
        sides,
        [id(4).parse().unwrap(), id(5).parse().unwrap()].into()
    );
    assert!(
        projection
            .parent
            .is_some_and(|parent| sides.contains(&parent))
    );
}

#[test]
fn a_move_back_to_the_legacy_base_does_not_conflict_with_a_new_destination() {
    let mut scene = Scene::new();
    let left = moved(&mut scene, 2, 4, &[]);
    let right = moved(&mut scene, 2, 5, &[]);
    let first = scene.merge(&[left], &[right]).unwrap().remove(0);
    let observation = scene.add(first, &[left, right]);
    let back = moved(&mut scene, 3, 1, &[left]);

    let appended = scene.merge(&[right, observation], &[back]).unwrap();

    let [setter] = appended.as_slice() else {
        panic!("expected one move, not {appended:?}")
    };
    check_revision(setter, OpKind::Move);
    assert_eq!(setter.resolves(), [observation]);
    assert_eq!(payload(setter), Payload::Move(id(5).parse().unwrap()));
}

#[test]
fn a_move_that_already_supersedes_the_sides_needs_only_a_revision_three_resolve() {
    let mut scene = Scene::new();
    let left = moved(&mut scene, 2, 4, &[]);
    let right = moved(&mut scene, 2, 5, &[]);
    let first = scene.merge(&[left], &[right]).unwrap().remove(0);
    let observation = scene.add(first, &[left, right]);
    let later = moved(&mut scene, 3, 6, &[left, right]);

    let appended = scene.merge(&[observation], &[later]).unwrap();

    let [resolve] = appended.as_slice() else {
        panic!("expected one resolve, not {appended:?}")
    };
    check_revision(resolve, OpKind::Resolve);
    assert_eq!(resolve.resolves(), [observation]);
    let Payload::Resolve(resolve) = payload(resolve) else {
        panic!("expected a resolve")
    };
    assert_eq!(resolve.parents, [later]);
    assert_eq!(
        resolve
            .targets
            .into_iter()
            .map(|target| target.part)
            .collect::<Vec<_>>(),
        [Part::Parent]
    );
}
