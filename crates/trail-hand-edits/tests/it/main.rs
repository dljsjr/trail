// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::unwrap_used)]

mod blocks;

use trail_file_format::{ParsedFile, parse_project, parse_task};
use trail_hand_edits::{CompareError, EditRefusal, Written};
use trail_id::EntityId;
use trail_identity_labels::{Identities, IdentityNames};
use trail_jcs::Value;
use trail_keys::{DisplayKeys, TaskKeyEntry};
use trail_payload::{Assignment, Relation};
use trail_schema::Schema;

pub fn known(identities: Vec<IdentityNames<'_>>) -> Identities<'_> {
    Identities::new(identities)
}

/// `file` as written from a state that has the tasks `tasks` and knows
/// `identities`.
pub fn written<'a>(
    file: &ParsedFile,
    tasks: &'a [TaskKeyEntry<'a>],
    identities: &'a Identities<'a>,
) -> Written<'a> {
    Written {
        file: file.clone(),
        tasks: DisplayKeys::new(tasks),
        identities,
    }
}

/// Compares files from states that know the same tasks and identities.
fn compare_knowing(
    identities: &Identities<'_>,
    edited: &ParsedFile,
    base: &ParsedFile,
    tip: &ParsedFile,
) -> Result<Vec<Assignment>, EditRefusal> {
    let [base, tip] = [base, tip].map(|file| written(file, &[], identities));
    match trail_hand_edits::compare(edited, &base, &tip, &Schema::format_1()) {
        Err(CompareError::Refused(refusal)) => Err(refusal),
        result => Ok(result.unwrap()),
    }
}

fn compare(
    edited: &ParsedFile,
    base: &ParsedFile,
    tip: &ParsedFile,
) -> Result<Vec<Assignment>, EditRefusal> {
    compare_knowing(&known(vec![]), edited, base, tip)
}

fn task(fields: &str, body: &str) -> ParsedFile {
    read(&task_text(fields, body))
}

/// A task file whose body was in conflict when it was written.
fn body_in_conflict(fields: &str, body: &str) -> ParsedFile {
    parse_task(&task_text(fields, body), &Schema::format_1(), true).unwrap()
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
    Assignment::UnsetField(field.parse().unwrap())
}

#[test]
fn a_hand_edit_adds_legacy_keys_in_storage_order() {
    let base = task("title: Original", "");
    let edited = task("title: Original\nlegacy_keys: [TRAIL-nxad, TRAIL-12]", "");

    assert_eq!(
        compare(&edited, &base, &base).unwrap(),
        [Assignment::Field {
            field: "legacy_keys".parse().unwrap(),
            value: Value::Array(vec![
                Value::String("TRAIL-12".into()),
                Value::String("TRAIL-nxad".into()),
            ]),
        }]
    );
}

#[test]
fn an_empty_legacy_key_list_unsets_the_field() {
    let base = task("title: Original\nlegacy_keys: [TRAIL-12]", "");
    let edited = task("title: Original\nlegacy_keys: []", "");

    assert_eq!(
        compare(&edited, &base, &base).unwrap(),
        [unset("legacy_keys")]
    );
}

#[test]
fn reordering_legacy_keys_is_not_an_edit() {
    let base = task("title: Original\nlegacy_keys: [TRAIL-12, TRAIL-nxad]", "");
    let edited = task("title: Original\nlegacy_keys: [TRAIL-nxad, TRAIL-12]", "");

    assert!(compare(&edited, &base, &base).unwrap().is_empty());
}

#[test]
fn deleting_the_line_of_a_field_unsets_it() {
    let base = task(
        "title: Original\nlegacy_keys: [TRAIL-12]\nresolution: DONE",
        "",
    );
    let edited = task("title: Original\nresolution: DONE", "");

    assert_eq!(
        compare(&edited, &base, &base).unwrap(),
        [unset("legacy_keys")]
    );
}

#[test]
fn a_deleted_line_is_no_edit_if_the_tip_has_no_value_either() {
    let base = task("title: Original\nlegacy_keys: [TRAIL-12]", "");
    let without = task("title: Original", "");

    assert_eq!(compare(&without, &base, &without).unwrap(), []);
}

#[test]
fn a_line_that_the_file_never_had_is_no_edit_when_the_tip_gains_it() {
    let base = task("title: Original", "");
    let tip = task("title: Original\nlegacy_keys: [TRAIL-12]", "");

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
        project_key: &project,
        legacy_keys: &[],
    });
    let tip_entries = [old_peer, retained, added, remote_added].map(|id| TaskKeyEntry {
        id,
        project_key: &project,
        legacy_keys: &[],
    });
    let base = task("title: First\nrelated: [APP-abcd, APP-aced]", "");
    let tip = task(
        "title: First\nrelated: [APP-abcd0, APP-aced, APP-abcd1]",
        "",
    );
    let file = task(
        "title: First\nrelated: [APP-ad00, APP-abcd, APP-abcd1, APP-ad00]",
        "",
    );
    let nobody = known(vec![]);
    let written = |file, entries| written(file, entries, &nobody);

    let expected = [(retained, false), (added, true)].map(|(peer, present)| Assignment::Relation {
        relation: Relation {
            relation: "related".parse().unwrap(),
            peer,
        },
        present,
    });
    assert_eq!(
        trail_hand_edits::compare(
            &file,
            &written(&base, &base_entries),
            &written(&tip, &tip_entries),
            &Schema::format_1()
        )
        .unwrap(),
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
    let [then, now] = [3, 4].map(|count| known(everyone().into_iter().take(count).collect()));
    let base = task("title: First\nreporter: Alice\nassignee: Bob", "");
    let tip = task("title: First\nreporter: Alice (abcd)\nassignee: Bob", "");
    let file = task("title: First\nreporter: Ali\nassignee: Carol (ca)", "");

    assert_eq!(
        trail_hand_edits::compare(
            &file,
            &written(&base, &[], &then),
            &written(&tip, &[], &now),
            &Schema::format_1()
        )
        .unwrap(),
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

    assert_eq!(
        compare(&new_key, &base, &base).unwrap_err(),
        EditRefusal::ProjectKey
    );
    assert_eq!(
        compare(&new_name, &base, &base).unwrap(),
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
    let with_assignee = |value: &str| task(&format!("title: First\nassignee: {value}"), "");
    let assignee: trail_payload::FieldName = "assignee".parse().unwrap();
    let base = with_assignee(&format!("\"{}\"", id("abce")));
    let compare = |file| compare_knowing(&identities, &with_assignee(file), &base, &base);

    for (input, expected) in [
        (
            "Alice",
            EditRefusal::AmbiguousIdentity {
                name: "Alice".into(),
                candidates: vec!["Alice (abcd)".into(), "Alice (abce)".into()],
            },
        ),
        ("Missing", EditRefusal::UnknownIdentity("Missing".into())),
        ("42", EditRefusal::IdentityValue(assignee.clone())),
    ] {
        assert_eq!(compare(input).unwrap_err(), expected);
    }
    let full = id("abcd").to_string();
    assert_eq!(
        compare(&full).unwrap(),
        [Assignment::Field {
            field: assignee.clone(),
            value: Value::String(full.clone()),
        }]
    );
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
    let title = Assignment::Field {
        field: "title".parse().unwrap(),
        value: Value::String("Edited".into()),
    };
    let priority = Assignment::Field {
        field: "priority".parse().unwrap(),
        value: Value::String("LOW".into()),
    };
    assert_eq!(
        compare(&plain, &base, &base).unwrap(),
        [priority, title.clone()]
    );
    let unedited_block = read(
        &text
            .replace("title: First", "title: Edited")
            .replace("priority: HIGH", "priority: 'HIGH'"),
    );
    assert_eq!(compare(&unedited_block, &base, &base).unwrap(), [title]);
}

#[test]
fn replacing_a_project_key_block_is_refused_as_a_rename() {
    let times = "created_at: 2026-12-02T00:00:00.000Z\nupdated_at: 2026-12-02T00:00:00.000Z";
    let base = parse_project(&format!(
        "---\n<<<<<<< conflict field key: side 1 of 2\nkey: APP\n||||||| base\nkey: AAA\n=======\nkey: WEB\n>>>>>>> conflict field key: side 2 of 2\nname: App\n{times}\n---\n"
    ), false).unwrap();
    let edited =
        parse_project(&format!("---\nkey: APP\nname: App\n{times}\n---\n"), false).unwrap();

    // The tip is still in conflict.
    assert_eq!(
        compare(&edited, &base, &base).unwrap_err(),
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

const TIMES: &str = "created_at: 2026-12-02T00:00:00.000Z\nupdated_at: 2026-12-02T00:00:00.000Z";

fn project(lines: &str) -> ParsedFile {
    parse_project(&format!("---\n{lines}\n{TIMES}\n---\n"), false).unwrap()
}

fn key_in_conflict() -> ParsedFile {
    project(
        "<<<<<<< conflict field key: side 1 of 2\nkey: APP\n||||||| base\nkey: AAA\n=======\nkey: WEB\n>>>>>>> conflict field key: side 2 of 2\nname: App",
    )
}

#[test]
fn a_removed_key_block_that_the_tip_already_settled_the_same_way_is_no_rename() {
    let edited = project("key: APP\nname: App");

    assert_eq!(compare(&edited, &key_in_conflict(), &edited).unwrap(), []);
}

#[test]
fn deleting_the_key_line_while_the_tip_shows_a_key_conflict_is_a_refused_rename() {
    let base = project("key: APP\nname: App");

    assert_eq!(
        compare(&project("name: App"), &base, &key_in_conflict()).unwrap_err(),
        EditRefusal::ProjectKey
    );
}

#[test]
fn a_relation_that_the_tip_already_changed_the_same_way_is_no_edit() {
    let peer = id("abcd");
    let without = task("title: First", "");
    let with = task(&format!("title: First\nrelated: [\"{peer}\"]"), "");

    let project = "APP".parse().unwrap();
    let peers = [TaskKeyEntry {
        id: peer,
        project_key: &project,
        legacy_keys: &[],
    }];
    let identities = known(vec![]);
    let with_known = written(&with, &peers, &identities);
    let without_known = written(&without, &peers, &identities);
    for (edited, base, tip) in [
        (&with, &without_known, &with_known),
        (&without, &with_known, &without_known),
    ] {
        assert!(
            trail_hand_edits::compare(edited, base, tip, &Schema::format_1())
                .unwrap()
                .is_empty()
        );
    }
}

#[test]
fn a_body_that_the_tip_already_shows_is_no_edit() {
    let base = task("title: First", "Old");
    let edited = task("title: First", "New");

    assert_eq!(compare(&edited, &base, &edited).unwrap(), []);
}

#[test]
fn a_word_written_in_another_case_than_the_base_shows_it_is_no_edit() {
    let base = task("title: First\nstatus: IN PROGRESS", "");
    let tip = task("title: First\nstatus: COMPLETE", "");
    let edited = task("title: First\nstatus: in progress", "");

    assert_eq!(compare(&edited, &base, &tip).unwrap(), []);
}

#[test]
fn an_unreadable_identity_label_in_the_written_base_or_tip_is_not_an_edit_refusal() {
    let bad_label = task("title: First\nassignee: Nobody known", "");
    let clear_label = task("title: First\nassignee: Sam", "");
    let identity = id("abcd");
    let edited = task(&format!("title: First\nassignee: \"{identity}\""), "");
    let known = known(vec![IdentityNames {
        id: identity,
        name: Some("Sam"),
        aliases: vec![],
    }]);
    let [bad_label, clear_label] =
        [&bad_label, &clear_label].map(|file| written(file, &[], &known));

    for (base, tip) in [(&bad_label, &clear_label), (&clear_label, &bad_label)] {
        let error = trail_hand_edits::compare(&edited, base, tip, &Schema::format_1()).unwrap_err();
        assert!(matches!(error, CompareError::WrittenIdentity(_)), "{error}");
    }
}
