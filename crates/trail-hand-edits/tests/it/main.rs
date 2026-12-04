mod blocks;

use trail_file_format::{ParsedFile, parse_project, parse_task};
use trail_hand_edits::{EditRefusal, FileContext, FileKeys, ImportPlan};
use trail_id::EntityId;
use trail_identity_labels::{Identities, IdentityNames};
use trail_jcs::Value;
use trail_keys::{DisplayKeys, TaskKeyEntry};
use trail_payload::{Assignment, Relation};
use trail_schema::Schema;

pub fn known(identities: Vec<IdentityNames<'_>>) -> Identities<'_> {
    Identities::new(identities, Default::default())
}

fn compare(
    edited: &ParsedFile,
    base: &ParsedFile,
    tip: &ParsedFile,
) -> Result<Vec<Assignment>, EditRefusal> {
    plan(edited, base, tip).map(|plan| plan.assignments)
}

fn plan(
    edited: &ParsedFile,
    base: &ParsedFile,
    tip: &ParsedFile,
) -> Result<ImportPlan, EditRefusal> {
    let no_keys = DisplayKeys::new(&[], Default::default());
    let keys = FileKeys {
        tasks: &no_keys,
        identities: &known(vec![]),
    };
    trail_hand_edits::compare(
        edited,
        base,
        tip,
        &FileContext {
            base: keys,
            tip: keys,
            schema: &Schema::format_1(),
        },
    )
}

fn task(fields: &str, body: &str) -> ParsedFile {
    read(&task_text(fields, body))
}

fn read(text: &str) -> ParsedFile {
    parse_task(text, &Schema::format_1(), false).unwrap()
}

fn task_text(fields: &str, body: &str) -> String {
    format!(
        "---\n{fields}\nproject: APP\nkind: TASK\n\
         created_at: 2026-12-02T00:00:00.000Z\nupdated_at: 2026-12-02T00:00:00.000Z\n---\n\n{body}\n"
    )
}

fn file_with_priority(title: &str, priority: &str) -> ParsedFile {
    task(&format!("title: {title}\npriority: {priority}"), "")
}

#[test]
fn a_field_is_an_edit_only_if_it_differs_from_base_and_tip() {
    let base = file_with_priority("Original title", "MEDIUM");
    let tip = file_with_priority("Current title", "HIGH");
    let title = "title".parse().unwrap();

    for (file, expected) in [
        (base.clone(), vec![]),
        (tip.clone(), vec![]),
        (
            file_with_priority("Edited by hand", "MEDIUM"),
            vec![Assignment::Field {
                field: title,
                value: Value::String("Edited by hand".into()),
            }],
        ),
    ] {
        assert_eq!(compare(&file, &base, &tip).unwrap(), expected);
    }
}

fn unset(field: &str) -> Assignment {
    Assignment::Field {
        field: field.parse().unwrap(),
        value: Value::Null,
    }
}

#[test]
fn deleting_the_line_of_a_field_unsets_it() {
    let base = task(
        "title: Original\nlegacy_key: TRAIL-12\nresolution: DONE",
        "",
    );
    let edited = task("title: Original\nresolution: DONE", "");

    assert_eq!(
        compare(&edited, &base, &base).unwrap(),
        [unset("legacy_key")]
    );
}

#[test]
fn a_deleted_line_is_no_edit_if_the_tip_has_no_value_either() {
    let base = task("title: Original\nlegacy_key: TRAIL-12", "");
    let without = task("title: Original", "");

    assert_eq!(compare(&without, &base, &without).unwrap(), []);
}

#[test]
fn a_line_that_the_file_never_had_is_no_edit_when_the_tip_gains_it() {
    let base = task("title: Original", "");
    let tip = task("title: Original\nlegacy_key: TRAIL-12", "");

    assert_eq!(compare(&base, &base, &tip).unwrap(), []);
}

#[test]
fn deleting_the_line_of_a_field_that_must_have_a_value_is_refused() {
    let base = task("title: Original\nstatus: NOT STARTED", "");
    for (edited, field) in [
        ("status: NOT STARTED", "title"),
        ("title: Original", "status"),
    ] {
        let refusal = compare(&task(edited, ""), &base, &base).unwrap_err();

        assert!(
            matches!(
                &refusal,
                EditRefusal::TaskField { field: found, source: trail_task::FieldValueError::Required }
                    if found.as_str() == field
            ),
            "{field}: {refusal:?}"
        );
    }
}

#[test]
fn body_lines_are_one_value_when_importing_hand_edits() {
    let base = task("title: Original", "First paragraph\n\nSecond paragraph");
    let tip = task(
        "title: Original",
        "First paragraph\n\nDifferent second paragraph",
    );
    let file = task("title: Original", "New first paragraph\n\nSecond paragraph");

    assert_eq!(
        compare(&file, &base, &tip).unwrap(),
        [Assignment::Body(
            "New first paragraph\n\nSecond paragraph".into()
        )]
    );
}

#[test]
fn a_timestamp_is_derived_and_cannot_be_edited_or_removed() {
    let base_text = task_text("title: First", "");
    let base = read(&base_text);
    for key in ["created_at", "updated_at"] {
        let before = format!("{key}: 2026-12-02T00:00:00.000Z\n");
        for line in [format!("{key}: 2026-12-02T12:00:00.000Z\n"), String::new()] {
            let edited = read(&base_text.replace(&before, &line));
            assert_eq!(
                compare(&edited, &base, &base).unwrap_err(),
                EditRefusal::Timestamp(key)
            );
        }
    }
}

#[test]
fn related_peers_compare_by_id_even_when_a_display_key_grows() {
    let project = "APP".parse().unwrap();
    let old_peer = id("abcd0");
    let retained = id("aced");
    let added = id("ad00");
    let remote_added = id("abcd1");
    let base_entries = [old_peer, retained, added].map(|id| TaskKeyEntry {
        id,
        project_key: Some(&project),
        legacy_key: None,
    });
    let tip_entries = [old_peer, retained, added, remote_added].map(|id| TaskKeyEntry {
        id,
        project_key: Some(&project),
        legacy_key: None,
    });
    let base_keys = DisplayKeys::new(&base_entries, Default::default());
    let tip_keys = DisplayKeys::new(&tip_entries, Default::default());
    let base = task("title: First\nrelated: [APP-abcd, APP-aced]", "");
    let tip = task(
        "title: First\nrelated: [APP-abcd0, APP-aced, APP-abcd1]",
        "",
    );
    let file = task(
        "title: First\nrelated: [APP-ad00, APP-abcd, APP-abcd1, APP-ad00]",
        "",
    );
    let context = FileContext {
        base: FileKeys {
            tasks: &base_keys,
            identities: &known(vec![]),
        },
        tip: FileKeys {
            tasks: &tip_keys,
            identities: &known(vec![]),
        },
        schema: &Schema::format_1(),
    };

    let expected = [(retained, false), (added, true)].map(|(peer, held)| Assignment::Relation {
        relation: Relation {
            relation: "related".parse().unwrap(),
            peer,
        },
        held,
    });
    assert_eq!(
        trail_hand_edits::compare(&file, &base, &tip, &context)
            .unwrap()
            .assignments,
        expected
    );
}

#[test]
fn a_placement_edit_is_refused_as_one_change() {
    let base_text = task_text("title: First", "");
    let base = read(&base_text);
    let tip = read(
        &base_text
            .replace("project: APP", "project: XYZ")
            .replace("kind: TASK", "kind: BUG"),
    );
    assert!(compare(&tip, &base, &tip).unwrap().is_empty());

    for (before, after) in [
        ("project: APP", "project: XYZ"),
        ("project: APP\n", ""),
        ("kind: TASK\n", ""),
        ("kind: TASK\n", "kind: SUBTASK\nparent: APP-abcd\n"),
    ] {
        let edited = read(&base_text.replace(before, after));
        assert_eq!(
            compare(&edited, &base, &tip).unwrap_err(),
            EditRefusal::Placement
        );
    }
    let child_text = base_text.replace("kind: TASK", "kind: SUBTASK\nparent: APP-abcd");
    let child = read(&child_text);
    let without_parent = read(&child_text.replace("parent: APP-abcd\n", ""));
    assert_eq!(
        compare(&without_parent, &child, &child).unwrap_err(),
        EditRefusal::Placement
    );
}

#[test]
fn identity_fields_import_ids_and_do_not_reimport_changed_labels() {
    let alice = id("abcd");
    let bob = id("bb00");
    let carol = id("ca00");
    let everyone = || {
        vec![
            IdentityNames {
                id: alice,
                name: Some("Alice"),
                aliases: vec!["Ali"],
            },
            IdentityNames {
                id: bob,
                name: Some("Bob"),
                aliases: vec![],
            },
            IdentityNames {
                id: carol,
                name: Some("Carol"),
                aliases: vec![],
            },
            IdentityNames {
                id: id("abce"),
                name: Some("Alice"),
                aliases: vec![],
            },
        ]
    };
    let no_tasks = DisplayKeys::new(&[], Default::default());
    let context = FileContext {
        base: FileKeys {
            tasks: &no_tasks,
            identities: &known(everyone().into_iter().take(3).collect()),
        },
        tip: FileKeys {
            tasks: &no_tasks,
            identities: &known(everyone()),
        },
        schema: &Schema::format_1(),
    };
    let base = task("title: First\nreporter: Alice\nassignee: Bob", "");
    let tip = task("title: First\nreporter: Alice (abcd)\nassignee: Bob", "");
    let file = task("title: First\nreporter: Ali\nassignee: Carol (ca)", "");

    assert_eq!(
        trail_hand_edits::compare(&file, &base, &tip, &context)
            .unwrap()
            .assignments,
        [Assignment::Field {
            field: "assignee".parse().unwrap(),
            value: Value::String(carol.to_string())
        }]
    );
}

#[test]
fn project_details_can_be_edited_but_the_key_is_refused() {
    let text = "---\nkey: APP\nname: Application\ncreated_at: 2026-12-02T00:00:00.000Z\nupdated_at: 2026-12-02T00:00:00.000Z\n---\n";
    let read = |text: &str| parse_project(text, false).unwrap();
    let base = read(text);
    let new_name = read(&text.replace("name: Application", "name: Program"));
    let new_key = read(&text.replace("key: APP", "key: XYZ"));
    let no_tasks = DisplayKeys::new(&[], Default::default());
    let keys = FileKeys {
        tasks: &no_tasks,
        identities: &known(vec![]),
    };
    let context = FileContext {
        base: keys,
        tip: keys,
        schema: &Schema::format_1(),
    };

    assert_eq!(
        trail_hand_edits::compare(&new_key, &base, &base, &context).unwrap_err(),
        EditRefusal::ProjectKey
    );
    assert_eq!(
        trail_hand_edits::compare(&new_name, &base, &base, &context)
            .unwrap()
            .assignments,
        [Assignment::Field {
            field: "name".parse().unwrap(),
            value: Value::String("Program".into())
        }]
    );
}

#[test]
fn changed_values_must_match_the_schema_and_are_stored_in_their_standard_form() {
    let base = file_with_priority("Original", "MEDIUM");
    let invalid = file_with_priority("Edited", "Urgent");
    let low = file_with_priority("Original", "low");
    let already_low = file_with_priority("Original", "LOW");

    let error = compare(&invalid, &base, &base).unwrap_err();
    let cause = std::error::Error::source(&error).unwrap();
    assert!(
        !cause
            .to_string()
            .contains(&std::error::Error::source(cause).unwrap().to_string())
    );
    assert_eq!(
        error.to_string(),
        "Couldn't use the value of field `priority`"
    );
    assert_eq!(
        compare(&low, &base, &base).unwrap(),
        [Assignment::Field {
            field: "priority".parse().unwrap(),
            value: Value::String("LOW".into()),
        }]
    );
    assert!(compare(&low, &base, &already_low).unwrap().is_empty());
}

#[test]
fn only_an_unambiguous_identity_can_replace_a_reference() {
    let identities = known(
        ["abcd", "abce"]
            .map(|prefix| IdentityNames {
                id: id(prefix),
                name: Some("Alice"),
                aliases: vec![],
            })
            .into(),
    );
    let no_tasks = DisplayKeys::new(&[], Default::default());
    let keys = FileKeys {
        tasks: &no_tasks,
        identities: &identities,
    };
    let context = FileContext {
        base: keys,
        tip: keys,
        schema: &Schema::format_1(),
    };
    let with_assignee = |value| task(&format!("title: First\nassignee: {value}"), "");
    let assignee: trail_payload::FieldName = "assignee".parse().unwrap();
    let base = with_assignee("Unknown old data");
    let compare = |file| trail_hand_edits::compare(&with_assignee(file), &base, &base, &context);

    for (input, expected) in [
        ("Alice", EditRefusal::AmbiguousIdentity("Alice".into())),
        ("Missing", EditRefusal::UnknownIdentity("Missing".into())),
        ("42", EditRefusal::IdentityValue(assignee.clone())),
    ] {
        assert_eq!(compare(input).unwrap_err(), expected);
    }
    let full = id("abcd").to_string();
    assert_eq!(
        compare(&full).unwrap().assignments,
        [Assignment::Field {
            field: assignee.clone(),
            value: Value::String(full.clone()),
        }]
    );
    let deleted = trail_hand_edits::compare(&task("title: First", ""), &base, &base, &context);
    assert_eq!(deleted.unwrap().assignments, [unset("assignee")]);
}

#[test]
fn an_edited_body_cannot_store_a_carriage_return() {
    let base = task("title: First", "Original body");
    let edited = task("title: Edited", "A broken\r line ending");

    assert_eq!(
        compare(&edited, &base, &base).unwrap_err(),
        EditRefusal::Body(trail_task::Error::Body)
    );
}

#[test]
fn editing_inside_conflict_markers_holds_the_file() {
    let text = task_text(
        "title: First\n<<<<<<< conflict field priority: side 1 of 2\npriority: HIGH\n||||||| base\npriority: MEDIUM\n=======\npriority: LOW\n>>>>>>> conflict field priority: side 2 of 2",
        "",
    );
    let base = read(&text);
    let edited_values = read(&text.replace("priority: HIGH", "priority: MEDIUM"));
    assert_eq!(
        compare(&edited_values, &base, &base).unwrap_err(),
        EditRefusal::ConflictBlock
    );
    let plain = file_with_priority("Edited", "LOW");
    let replacement = plan(&plain, &base, &base).unwrap();
    assert_eq!(
        replacement.replacements,
        [Assignment::Field {
            field: "priority".parse().unwrap(),
            value: Value::String("LOW".into()),
        }]
    );
    assert_eq!(
        replacement.assignments,
        [Assignment::Field {
            field: "title".parse().unwrap(),
            value: Value::String("Edited".into()),
        }]
    );
    let unedited_block = read(
        &text
            .replace("title: First", "title: Edited")
            .replace("priority: HIGH", "priority: 'HIGH'"),
    );
    let unchanged = plan(&unedited_block, &base, &base).unwrap();
    assert!(unchanged.replacements.is_empty());
    assert_eq!(
        unchanged.assignments,
        [Assignment::Field {
            field: "title".parse().unwrap(),
            value: Value::String("Edited".into()),
        }]
    );
}

#[test]
fn replacing_a_project_key_block_is_refused_as_a_rename() {
    let times = "created_at: 2026-12-02T00:00:00.000Z\nupdated_at: 2026-12-02T00:00:00.000Z";
    let base = parse_project(&format!(
        "---\n<<<<<<< conflict field key: side 1 of 2\nkey: APP\n||||||| base\nkey: AAA\n=======\nkey: WEB\n>>>>>>> conflict field key: side 2 of 2\nname: App\n{times}\n---\n"
    ), false).unwrap();
    let edited =
        parse_project(&format!("---\nkey: APP\nname: App\n{times}\n---\n"), false).unwrap();
    let no_keys = DisplayKeys::new(&[], Default::default());
    let keys = FileKeys {
        tasks: &no_keys,
        identities: &known(vec![]),
    };
    let context = FileContext {
        base: keys,
        tip: keys,
        schema: &Schema::format_1(),
    };

    assert_eq!(
        trail_hand_edits::compare(&edited, &base, &edited, &context).unwrap_err(),
        EditRefusal::ProjectKey
    );
}

fn id(prefix: &str) -> EntityId {
    format!("{prefix:0<52}").parse().unwrap()
}

#[test]
fn a_kind_written_in_another_way_is_no_move() {
    let base = task("title: Original", "");
    let edited = read(&task_text("title: Original", "").replace("kind: TASK", "kind: task"));

    assert_eq!(compare(&edited, &base, &base).unwrap(), []);
}
