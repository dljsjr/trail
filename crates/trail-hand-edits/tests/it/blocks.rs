use trail_hand_edits::{EditRefusal, FileContext, FileKeys, FileKind};
use trail_identity_labels::IdentityNames;
use trail_jcs::Value;
use trail_keys::DisplayKeys;
use trail_payload::Assignment;
use trail_schema::Schema;

use crate::{id, known, plan, task};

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
fn removing_the_block_of_a_field_that_must_have_a_value_is_refused() {
    let base = task(PRIORITY, "");
    let edited = task("title: First", "");

    assert!(matches!(
        plan(&edited, &base, &base),
        Err(EditRefusal::TaskField {
            field,
            source: trail_task::FieldValueError::Required,
        }) if field.as_str() == "priority"
    ));
}

#[test]
fn a_removed_block_with_no_line_chooses_no_value() {
    let fields = PRIORITY
        .replace("field priority", "field legacy_key")
        .replace("priority:", "legacy_key:");
    let base = task(&fields, "");
    let edited = task("title: First", "");

    let edits = plan(&edited, &base, &base).unwrap();
    assert!(edits.assignments.is_empty());
    assert_eq!(
        edits.replacements,
        [Assignment::Field {
            field: "legacy_key".parse().unwrap(),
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
        matches!(plan(&edited, &base, &base), Err(EditRefusal::TaskField { field, source: trail_task::FieldValueError::Title(trail_one_line::InvalidTitle::Empty) }) if field.as_str() == "title")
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
    let identities = known(vec![
        IdentityNames {
            id: id("aaaa"),
            name: Some("Alice"),
            aliases: vec!["Al"],
        },
        IdentityNames {
            id: id("bbbb"),
            name: Some("Bob"),
            aliases: vec![],
        },
        IdentityNames {
            id: id("cccc"),
            name: Some("Bob"),
            aliases: vec![],
        },
    ]);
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
        ("Alice", id("aaaa")),
        ("Al", id("aaaa")),
        ("Bob (bbbb)", id("bbbb")),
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
