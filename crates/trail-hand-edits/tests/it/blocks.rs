use trail_hand_edits::{EditRefusal, FileContext, FileKeys, FileKind, IdentityKey};
use trail_jcs::Value;
use trail_keys::DisplayKeys;
use trail_payload::Assignment;
use trail_schema::Schema;

use crate::{id, plan, task};

const PRIORITY: &str = "\
title: First
<<<<<<< conflict field priority: side 1 of 2
priority: HIGH
||||||| base
priority: MEDIUM
=======
priority: LOW
>>>>>>> conflict field priority: side 2 of 2";

#[test]
fn a_removed_unknown_note_counts_beside_another_edit() {
    let note = "0123456789abcdefghjkmnpqrstvwxyz0123456789abcdefghjg";
    let base = task(
        &format!(
            "title: First\n<<<<<<< conflict note future_kind {note}\nNote text.\n>>>>>>> conflict note future_kind {note} ends"
        ),
        "",
    );
    let edited = task("title: Edited", "");
    let tasks = DisplayKeys::new(&[], Default::default());
    let keys = FileKeys {
        tasks: &tasks,
        identities: &[],
    };

    let result = trail_hand_edits::compare(
        &edited,
        &base,
        &base,
        &FileContext {
            kind: FileKind::Task,
            base: keys,
            tip: keys,
            schema: &Schema::format_1(),
        },
    )
    .unwrap();

    assert_eq!(result.removed_notes, [note.parse().unwrap()]);
    assert!(result.replacements.is_empty());
    assert_eq!(
        result.assignments,
        [Assignment::Field {
            field: "title".parse().unwrap(),
            value: Value::String("Edited".into())
        }]
    );
}

#[test]
fn removing_a_field_block_without_a_plain_line_is_refused() {
    let base = task(PRIORITY, "");
    let edited = task("title: First", "");

    assert_eq!(
        plan(&edited, &base, &base).unwrap_err(),
        EditRefusal::MissingField("priority".into())
    );
}

#[test]
fn an_explicit_null_replaces_an_optional_field_block_with_one_unsetting_assignment() {
    let fields = PRIORITY
        .replace("field priority", "field memo")
        .replace("priority:", "memo:");
    let base = task(&fields, "");
    let edited = task("title: First\nmemo: null", "");

    let edits = plan(&edited, &base, &base).unwrap();
    assert!(edits.assignments.is_empty());
    assert_eq!(
        edits.replacements,
        [Assignment::Field {
            field: "memo".parse().unwrap(),
            value: Value::Null,
        }]
    );
}

#[test]
fn replacing_a_title_with_an_empty_string_is_refused() {
    let base = task(
        "\
<<<<<<< conflict title: side 1 of 2
title: First
||||||| base
title: Base
=======
title: Second
>>>>>>> conflict title: side 2 of 2",
        "",
    );
    let edited = task("title: \"\"", "");

    assert!(
        matches!(plan(&edited, &base, &base), Err(EditRefusal::TaskField { field, source: trail_task::FieldValueError::Title(trail_task::Error::Title) }) if field.as_str() == "title")
    );
}

#[test]
fn replacing_an_identity_block_normalizes_known_names_aliases_and_prefixes() {
    let base = task(
        "\
title: First
<<<<<<< conflict field assignee: side 1 of 2
assignee: Alice
||||||| base
=======
assignee: Bob
>>>>>>> conflict field assignee: side 2 of 2",
        "",
    );
    let identities = [
        IdentityKey {
            id: id("aaaa"),
            name: Some("Alice"),
            aliases: &["Al"],
        },
        IdentityKey {
            id: id("bbbb"),
            name: Some("Bob"),
            aliases: &[],
        },
        IdentityKey {
            id: id("cccc"),
            name: Some("Bob"),
            aliases: &[],
        },
    ];
    let tasks = DisplayKeys::new(&[], Default::default());
    let keys = FileKeys {
        tasks: &tasks,
        identities: &identities,
    };
    let context = FileContext {
        kind: FileKind::Task,
        base: keys,
        tip: keys,
        schema: &Schema::format_1(),
    };
    for (text, expected) in [
        ("Alice", identities[0].id),
        ("Al", identities[0].id),
        ("Bob (bbbb)", identities[1].id),
    ] {
        let edited = task(&format!("title: First\nassignee: {text}"), "");
        let edits = trail_hand_edits::compare(&edited, &base, &base, &context).unwrap();
        assert!(edits.assignments.is_empty());
        assert_eq!(
            edits.replacements,
            [Assignment::Field {
                field: "assignee".parse().unwrap(),
                value: Value::String(expected.to_string()),
            }]
        );
    }
}
