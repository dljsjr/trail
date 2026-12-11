// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::unwrap_used)]

mod blocks;

use trail_id::EntityId;
use trail_identity_labels::{Candidate, Identities, IdentityNames, LookupRefusal};
use trail_jcs::Value;
use trail_keys::ResolveError;
use trail_md_edit::EditRefusal;
use trail_payload::{Assignment, Relation};
use trail_schema::{Schema, fields};
use trail_task_md::{
    BlockValues, Body, FieldLine, ParentReference, ParsedFile, ParsedLocation, SpelledId, TaskFile,
    WrittenLocation, WrittenParent, WrittenValue, parse_task,
};

pub fn known(identities: Vec<(EntityId, IdentityNames<'_>)>) -> Identities<'_> {
    identities.into_iter().collect()
}

fn resolve_spelling(spelling: &str, tasks: &[(&str, EntityId)]) -> Result<EntityId, ResolveError> {
    let candidates: Vec<_> = tasks
        .iter()
        .filter_map(|&(key, id)| (key == spelling).then_some(id))
        .collect();
    match candidates.as_slice() {
        [] => Err(ResolveError::NotFound(spelling.to_owned())),
        [id] => Ok(*id),
        _ => Err(ResolveError::Ambiguous {
            reference: spelling.to_owned(),
            candidates,
        }),
    }
}

/// Build a generated input from the named values supplied by a test fixture.
fn written(file: &ParsedFile, tasks: &[(&str, EntityId)], identities: &Identities<'_>) -> TaskFile {
    let schema = Schema::format_1();
    let fields = file
        .fields
        .iter()
        .map(|(name, line)| {
            let line = match line {
                FieldLine::Plain(value) => {
                    let value = if name == &fields::STATUS {
                        WrittenValue::Status(
                            schema.parse_task_status(value.as_str().unwrap()).unwrap(),
                        )
                    } else if name == &fields::RESOLUTION {
                        WrittenValue::Resolution(
                            schema
                                .parse_task_resolution(value.as_str().unwrap())
                                .unwrap(),
                        )
                    } else if fields::is_identity_reference(trail_op::EntityType::Task, name) {
                        let spelling = value.as_str().unwrap().to_owned();
                        WrittenValue::Identity(SpelledId {
                            id: identities.resolve(&spelling).unwrap(),
                            spelling,
                        })
                    } else {
                        WrittenValue::Json(value.clone())
                    };
                    FieldLine::Plain(value)
                }
                FieldLine::Block(block) => {
                    let shown = |value: &Option<Value>| value.clone().map(WrittenValue::Json);
                    FieldLine::Block(BlockValues {
                        base: shown(&block.base),
                        sides: block.sides.map_ref(shown),
                    })
                }
            };
            (name.clone(), line)
        })
        .collect();
    let relations = file
        .relations
        .iter()
        .map(|(relation, peers)| {
            (
                relation.clone(),
                peers
                    .iter()
                    .map(|peer| SpelledId {
                        id: resolve_spelling(peer.as_str(), tasks).unwrap(),
                        spelling: peer.to_string(),
                    })
                    .collect(),
            )
        })
        .collect();
    let instant = 1_796_169_600_000_u64.try_into().unwrap();
    let (body, body_block) = match &file.body {
        Body::Plain(body) => (body.clone(), None),
        Body::Block(block) => (String::new(), Some(block.clone())),
    };
    let spelled = |spelling: &str| SpelledId {
        id: trail_id::OpId::of(spelling.as_bytes()).into(),
        spelling: spelling.to_owned(),
    };
    let location = match &file.location {
        ParsedLocation::Lines { project, parent } => WrittenLocation::Lines {
            project: project.as_ref().map(|project| spelled(project.as_str())),
            parent: parent.as_ref().map(|parent| spelled(parent.as_str())),
        },
        ParsedLocation::Block(values) => {
            let show = |value: &ParentReference| match value {
                ParentReference::Project(project) => {
                    WrittenParent::Project(spelled(project.as_str()))
                }
                ParentReference::Task(parent) => WrittenParent::Task(spelled(parent.as_str())),
            };
            WrittenLocation::Block(BlockValues {
                base: show(&values.base),
                sides: values.sides.map_ref(show),
            })
        }
    };
    TaskFile {
        location,
        kind: file.kind.clone().unwrap(),
        fields,
        created_at: instant,
        updated_at: instant,
        relations,
        body,
        body_block,
        divergence: None,
    }
}

fn compare_written(
    edited: &ParsedFile,
    base: &TaskFile,
    tip: &TaskFile,
    tasks: &[(&str, EntityId)],
    identities: &Identities<'_>,
) -> Result<Vec<Assignment>, EditRefusal> {
    let schema = Schema::format_1();
    let status = match tip.fields.get(&fields::STATUS) {
        Some(FieldLine::Plain(WrittenValue::Status(status))) => status,
        _ => schema.initial_status(),
    };
    let resolution = match tip.fields.get(&fields::RESOLUTION) {
        Some(FieldLine::Plain(WrittenValue::Resolution(resolution))) => Some(resolution),
        _ => None,
    };
    let edits = trail_md_edit::compare(
        edited,
        base,
        tip,
        |reference| resolve_spelling(reference.as_str(), tasks).map_err(EditRefusal::from),
        |reference| Ok(trail_id::OpId::of(reference.as_str().as_bytes()).into()),
        identities,
        &schema,
    )?;
    let destination = edits.destination();
    let mut assignments = edits.assignments(&schema, status, resolution)?;
    assignments.extend(destination.map(|value| Assignment::Parent(value.id())));
    Ok(assignments)
}

/// Compares files from states that know the same tasks and identities.
fn compare_knowing(
    identities: &Identities<'_>,
    edited: &ParsedFile,
    base: &ParsedFile,
    tip: &ParsedFile,
) -> Result<Vec<Assignment>, EditRefusal> {
    let [base, tip] = [base, tip].map(|file| written(file, &[], identities));
    compare_written(edited, &base, &tip, &[], identities)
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
    parse_task(&task_text(fields, body), &Schema::format_1(), Some(7)).unwrap()
}

fn read(text: &str) -> ParsedFile {
    parse_task(text, &Schema::format_1(), None).unwrap()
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
fn body_lines_are_one_value_in_a_markdown_draft() {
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
    let old_peer = id("abcd0");
    let retained = id("aced");
    let added = id("ad00");
    let remote_added = id("abcd1");
    let base_entries = [("APP-abcd", old_peer), ("APP-aced", retained)];
    let tip_entries = [
        ("APP-abcd0", old_peer),
        ("APP-aced", retained),
        ("APP-ad00", added),
        ("APP-abcd1", remote_added),
    ];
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
        compare_written(
            &file,
            &written(&base, &base_entries),
            &written(&tip, &tip_entries),
            &tip_entries,
            &nobody
        )
        .unwrap(),
        expected
    );
}

#[test]
fn an_unchanged_peer_keeps_its_starting_id_when_the_tip_reuses_the_spelling() {
    let old = id("abcd0");
    let new = id("abcd1");
    let before = [("APP-abcd", old)];
    let after = [("OTHER-abcd", old), ("APP-abcd", new)];
    let base = task("title: First\nrelated: [APP-abcd]", "");
    let tip = task("title: First\nrelated: [OTHER-abcd, APP-abcd]", "");
    let nobody = known(vec![]);

    let changes = compare_written(
        &base,
        &written(&base, &before, &nobody),
        &written(&tip, &after, &nobody),
        &after,
        &nobody,
    );

    assert_eq!(changes.unwrap(), []);
}

#[test]
fn a_spelling_copied_to_a_different_relation_resolves_at_the_tip() {
    let first = id("abcd0");
    let second = id("abcd1");
    let before = [("APP-abcd", first)];
    let after = [
        ("APP-abcd0", first),
        ("APP-abcd", first),
        ("APP-abcd", second),
    ];
    let base = task("title: First\nrelated: [APP-abcd]", "");
    let tip = task("title: First\nrelated: [APP-abcd0]", "");
    let edited = task(
        "title: First\nrelated: [APP-abcd]\ndepends_on: [APP-abcd]",
        "",
    );
    let nobody = known(vec![]);

    let result = compare_written(
        &edited,
        &written(&base, &before, &nobody),
        &written(&tip, &after, &nobody),
        &after,
        &nobody,
    );

    assert!(
        matches!(result, Err(EditRefusal::Resolve(trail_keys::ResolveError::Ambiguous { candidates, .. })) if candidates == [id("abcd0"), id("abcd1")])
    );
}

#[test]
fn kind_is_fixed_and_removing_the_parent_selects_the_written_project() {
    let base_text = task_text("title: First", "");
    let base = read(&base_text);
    let tip = read(
        &base_text
            .replace("project: APP", "project: XYZ")
            .replace("kind: TASK", "kind: BUG"),
    );
    assert!(compare(&tip, &base, &tip).unwrap().is_empty());

    for (before, after, error) in [
        ("project: APP\n", "", EditRefusal::ProjectRequired),
        ("kind: TASK\n", "", EditRefusal::Kind),
        (
            "kind: TASK\n",
            "kind: SUBTASK\nparent: APP-abcd\n",
            EditRefusal::Kind,
        ),
    ] {
        let edited = read(&base_text.replace(before, after));
        assert_eq!(compare(&edited, &base, &tip).unwrap_err(), error);
    }
    let child_text = base_text.replace("kind: TASK", "kind: SUBTASK\nparent: APP-abcd");
    let child = read(&child_text);
    let without_parent = read(&child_text.replace("parent: APP-abcd\n", ""));
    assert_eq!(
        compare(&without_parent, &child, &child).unwrap(),
        [Assignment::Parent(trail_id::OpId::of(b"APP").into())]
    );
}

#[test]
fn identity_fields_import_ids_and_do_not_reimport_changed_labels() {
    let alice = id("abcd");
    let bob = id("bb00");
    let carol = id("ca00");
    let everyone = || {
        vec![
            (
                alice,
                IdentityNames {
                    name: "Alice",
                    aliases: vec!["Ali"],
                },
            ),
            (
                bob,
                IdentityNames {
                    name: "Bob",
                    aliases: vec![],
                },
            ),
            (
                carol,
                IdentityNames {
                    name: "Carol",
                    aliases: vec![],
                },
            ),
            (
                id("abce"),
                IdentityNames {
                    name: "Alice",
                    aliases: vec![],
                },
            ),
        ]
    };
    let [then, now] = [3, 4].map(|count| known(everyone().into_iter().take(count).collect()));
    let base = task("title: First\nreporter: Alice\nassignee: Bob", "");
    let tip = task("title: First\nreporter: Alice (abcd)\nassignee: Bob", "");
    let file = task("title: First\nreporter: Ali\nassignee: Carol (ca)", "");

    assert_eq!(
        compare_written(
            &file,
            &written(&base, &[], &then),
            &written(&tip, &[], &now),
            &[],
            &now
        )
        .unwrap(),
        [Assignment::Field {
            field: "assignee".parse().unwrap(),
            value: Value::String(carol.to_string())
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
            .map(|prefix| {
                (
                    id(prefix),
                    IdentityNames {
                        name: "Alice",
                        aliases: vec![],
                    },
                )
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
            EditRefusal::Identity(LookupRefusal::Ambiguous {
                name: "Alice".into(),
                candidates: ["abcd", "abce"]
                    .map(|prefix| Candidate {
                        id: id(prefix),
                        label: format!("Alice ({prefix})"),
                    })
                    .into(),
            }),
        ),
        (
            "Missing",
            EditRefusal::Identity(LookupRefusal::UnknownName("Missing".into())),
        ),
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
    for modified in [
        text.replace("priority: HIGH", "priority: MEDIUM"),
        text.replace("priority: MEDIUM", "priority: LOW"),
        text.replace("priority: HIGH", "priority: TEMP")
            .replace("priority: LOW", "priority: HIGH")
            .replace("priority: TEMP", "priority: LOW"),
    ] {
        assert_eq!(
            compare(&read(&modified), &base, &base).unwrap_err(),
            EditRefusal::ConflictBlock
        );
    }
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
            .replace("<<<<<<< ", "<<<<<<<< ")
            .replace("||||||| ", "|||||||| ")
            .replace("=======\n", "========\n")
            .replace(">>>>>>> ", ">>>>>>>> ")
            .replace("priority: HIGH", "priority: 'HIGH' # same side")
            .replace('\n', "\r\n"),
    );
    assert_eq!(compare(&unedited_block, &base, &base).unwrap(), [title]);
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

#[test]
fn a_relation_that_the_tip_already_changed_the_same_way_is_no_edit() {
    let peer = id("abcd");
    let spelling = peer.to_string();
    let without = task("title: First", "");
    let with = task(&format!("title: First\nrelated: [\"{spelling}\"]"), "");
    let peers = [(spelling.as_str(), peer)];
    let identities = known(vec![]);
    let with_known = written(&with, &peers, &identities);
    let without_known = written(&without, &peers, &identities);
    for (edited, base, tip) in [
        (&with, &without_known, &with_known),
        (&without, &with_known, &without_known),
    ] {
        assert!(
            compare_written(edited, base, tip, &peers, &identities)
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
