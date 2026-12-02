use trail_conflict_view::{ConflictView, Note, NoteKind, conflicts};
use trail_id::EntityId;
use trail_op::OpKind;
use trail_projection::project;

use crate::support::{PROJECT, create, log, record, target};

#[test]
fn an_unknown_kind_is_a_note_until_a_resolve_names_it() {
    let first = create();
    let item = first.entity();
    let target = target(item, "body");
    let note = record(
        Some(item),
        OpKind::Conflict,
        2,
        &format!(
            r#"{{"kind":"new_kind","metadata":{{"payload":23}},"parents":["{}"],"targets":[{target}]}}"#,
            first.id()
        ),
        vec![],
    );
    let id = note.id();
    let view = |log: trail_log::Log| conflicts(&log, &project(&log).open_conflicts).unwrap();
    assert_eq!(
        view(log([first.clone(), note.clone()]))[&item],
        [ConflictView::Note(Note {
            id,
            kind: NoteKind::Other("new_kind".parse().unwrap())
        })]
    );

    let resolve = record(
        Some(item),
        OpKind::Resolve,
        3,
        &format!(r#"{{"parents":["{id}"],"targets":[{target}]}}"#),
        vec![id],
    );
    assert!(view(log([first, note, resolve])).is_empty());
}

#[test]
fn a_rule_conflict_is_a_note_on_each_distinct_target_not_only_its_home() {
    let first = create();
    let home = first.entity();
    let other: EntityId = PROJECT.parse().unwrap();
    let mut targets = [
        target(home, "placement"),
        target(other, "body"),
        target(other, "field:title"),
    ];
    targets.sort();
    let rule = record(
        Some(home),
        OpKind::Conflict,
        2,
        &format!(
            r#"{{"kind":"rule","metadata":{{"rule":"future_rule","extra":"data"}},"parents":["{}"],"targets":[{}]}}"#,
            first.id(),
            targets.join(",")
        ),
        vec![],
    );
    let id = rule.id();
    let log = log([first, rule]);
    let projection = project(&log);
    let views = conflicts(&log, &projection.open_conflicts).unwrap();
    let note = ConflictView::Note(Note {
        id,
        kind: NoteKind::Rule("future_rule".to_owned()),
    });

    for item in [home, other] {
        assert_eq!(views[&item], std::slice::from_ref(&note));
    }
}
