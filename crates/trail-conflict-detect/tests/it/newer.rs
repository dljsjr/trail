//! A merge that can't judge an entity fails (spec 11.3).

use trail_conflict_detect::Error;

use crate::scene::Scene;

#[test]
fn newer_data_in_an_entity_that_changed_on_both_sides_fails_the_merge() {
    let mut scene = Scene::new();
    let a = scene.newer(2, &[]);
    let b = scene.write(2, trail_op::OpKind::SetBody, r#"{"body":"b"}"#, &[]);

    let error = scene.merge(&[a], &[b]).unwrap_err();

    assert!(
        matches!(&error, Error::NewerData { entity, .. } if *entity == scene.entity()),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        format!(
            "Can't merge task {}: it has changes from a newer version of Trail",
            scene.entity()
        )
    );
}

#[test]
fn newer_data_in_an_entity_that_changed_on_one_side_is_only_copied() {
    let mut scene = Scene::new();
    let a = scene.newer(2, &[]);

    assert_eq!(scene.merge(&[a], &[]).unwrap(), []);
}
