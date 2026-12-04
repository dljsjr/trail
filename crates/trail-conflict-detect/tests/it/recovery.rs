use trail_conflict_detect::Error;
use trail_conflict_detect::NotIntroduced;
use trail_id::EntityId;
use trail_payload::Part;
use trail_recovery::{Recover, Recovery};

#[test]
fn a_history_that_conflict_detection_cannot_explain_is_a_bug() {
    let entity: EntityId = "0".repeat(52).parse().unwrap();
    let operation = "0".repeat(52).parse().unwrap();
    let bugs = [
        Error::Causality(NotIntroduced(operation)),
        Error::NoBase {
            entity,
            part: Part::Body,
        },
        Error::RelationConflict(entity),
        Error::UnknownChange {
            entity,
            change: operation,
        },
    ];

    for error in bugs {
        assert_eq!(error.recovery(), Some(Recovery::Bug), "{error}");
    }
}
