use trail_identity_labels::IdentityNames;
use trail_jcs::Value;
use trail_md_edit::EditRefusal;
use trail_payload::Assignment;

use crate::{compare, compare_knowing, id, known, task};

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
        compare(&edited, &base, &base),
        Err(EditRefusal::TaskField {
            field,
            source: trail_task::FieldValueError::Required,
        }) if field.as_str() == "priority"
    ));
}

#[test]
fn a_removed_block_with_no_line_chooses_no_value() {
    let base = task(
        "\
title: First
<<<<<<< conflict field legacy_keys: side 1 of 2
legacy_keys: [APP-1]
||||||| base
legacy_keys: [APP-2]
=======
legacy_keys: [APP-3]
>>>>>>> conflict field legacy_keys: side 2 of 2",
        "",
    );
    let edited = task("title: First", "");

    assert_eq!(
        compare(&edited, &base, &base).unwrap(),
        [crate::unset("legacy_keys")]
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
        matches!(compare(&edited, &base, &base), Err(EditRefusal::TaskField { field, source: trail_task::FieldValueError::Title(trail_one_line::InvalidTitle::Empty) }) if field.as_str() == "title")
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
        (
            id("aaaa"),
            IdentityNames {
                name: "Alice",
                aliases: vec!["Al"],
            },
        ),
        (
            id("bbbb"),
            IdentityNames {
                name: "Bob",
                aliases: vec![],
            },
        ),
        (
            id("cccc"),
            IdentityNames {
                name: "Bob",
                aliases: vec![],
            },
        ),
    ]);
    for (text, expected) in [
        ("Alice", id("aaaa")),
        ("Al", id("aaaa")),
        ("Bob (bbbb)", id("bbbb")),
    ] {
        let edited = task(&format!("title: First\nassignee: {text}"), "");

        assert_eq!(
            compare_knowing(&identities, &edited, &base, &base).unwrap(),
            [Assignment::Field {
                field: "assignee".parse().unwrap(),
                value: Value::String(expected.to_string()),
            }]
        );
    }
}

#[test]
fn a_removed_block_imports_its_replacement_unless_the_tip_plainly_shows_it() {
    let base = task(PRIORITY, "");
    let chosen = Assignment::Field {
        field: "priority".parse().unwrap(),
        value: Value::String("LOW".into()),
    };
    let still_in_conflict = PRIORITY;
    let settled_otherwise = "title: First\npriority: HIGH";
    let settled_the_same_way = "title: First\npriority: LOW";
    for (word, tip, expected) in [
        ("LOW", still_in_conflict, vec![chosen.clone()]),
        ("LOW", settled_otherwise, vec![chosen.clone()]),
        ("LOW", settled_the_same_way, vec![]),
        ("low", still_in_conflict, vec![chosen]),
        ("low", settled_the_same_way, vec![]),
    ] {
        let edited = task(&format!("title: First\npriority: {word}"), "");

        let edits = compare(&edited, &base, &task(tip, "")).unwrap();

        assert_eq!(edits, expected, "{word}, {tip}");
    }
}

#[test]
fn a_removed_body_block_imports_nothing_when_the_tip_already_shows_the_text() {
    let body = "\
<<<<<<< conflict body: side 1 of 2
Ours
||||||| base
=======
Theirs
>>>>>>> conflict body: side 2 of 2";
    let base = crate::body_in_conflict("title: First", body);
    let edited = task("title: First", "Theirs");

    let already = compare(&edited, &base, &task("title: First", "Theirs")).unwrap();
    assert_eq!(already, []);

    let open = compare(&edited, &base, &base).unwrap();
    assert_eq!(open, [Assignment::Body("Theirs".into())]);
}
