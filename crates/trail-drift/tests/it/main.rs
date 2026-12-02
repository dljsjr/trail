mod blocks;

use trail_drift::{HeldReason, IdentityKey, ImportPlan, PageContext, PageKeys, PageKind};
use trail_id::EntityId;
use trail_jcs::Value;
use trail_keys::{BoardKeys, TaskKeyEntry};
use trail_page::{Page, parse};
use trail_payload::{Assignment, Relation};
use trail_vocab::Vocabulary;

fn compare(edited: &Page, base: &Page, tip: &Page) -> Result<Vec<Assignment>, HeldReason> {
    plan(edited, base, tip).map(|plan| plan.assignments)
}

fn plan(edited: &Page, base: &Page, tip: &Page) -> Result<ImportPlan, HeldReason> {
    let no_keys = BoardKeys::new(&[], Default::default());
    let keys = PageKeys {
        tasks: &no_keys,
        identities: &[],
    };
    trail_drift::compare(
        edited,
        base,
        tip,
        &PageContext {
            kind: PageKind::Task,
            base: keys,
            tip: keys,
            tip_fields: &fields(tip),
            alternate: None,
            vocabulary: &Vocabulary::format_1(),
        },
    )
}

fn task(fields: &str, body: &str) -> Page {
    read(&task_text(fields, body))
}

fn read(text: &str) -> Page {
    parse(text, &["related".parse().unwrap()], false).unwrap()
}

fn task_text(fields: &str, body: &str) -> String {
    format!(
        "---\n{fields}\nproject: APP\nkind: TASK\n\
         created_at: 2026-12-02T00:00:00.000Z\nupdated_at: 2026-12-02T00:00:00.000Z\n---\n\n{body}\n"
    )
}

fn page(title: &str, priority: &str) -> Page {
    task(&format!("title: {title}\npriority: {priority}"), "")
}

#[test]
fn a_field_is_an_edit_only_if_it_differs_from_both_renderings() {
    let base = page("Original title", "MEDIUM");
    let tip = page("Current title", "HIGH");
    let title = "title".parse().unwrap();

    for (file, expected) in [
        (base.clone(), vec![]),
        (tip.clone(), vec![]),
        (
            page("Edited by hand", "MEDIUM"),
            vec![Assignment::Field {
                field: title,
                value: Value::String("Edited by hand".into()),
            }],
        ),
    ] {
        assert_eq!(compare(&file, &base, &tip).unwrap(), expected);
    }
}

#[test]
fn null_unsets_a_field_but_deleting_its_line_holds_the_whole_edit() {
    let base = task("title: Original\nlegacy_key: TRAIL-12", "");
    let missing = task("title: Edited", "");
    let null = task("title: Edited\nlegacy_key: null", "");

    assert_eq!(
        compare(&missing, &base, &base).unwrap_err(),
        HeldReason::MissingField("legacy_key".into())
    );
    assert!(
        compare(&null, &base, &base)
            .unwrap()
            .contains(&Assignment::Field {
                field: "legacy_key".parse().unwrap(),
                value: Value::Null,
            })
    );
}

#[test]
fn body_lines_are_one_value_for_drift() {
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
                HeldReason::Timestamp(key)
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
    let base_keys = BoardKeys::new(&base_entries, Default::default());
    let tip_keys = BoardKeys::new(&tip_entries, Default::default());
    let base = task("title: First\nrelated: [APP-abcd, APP-aced]", "");
    let tip = task(
        "title: First\nrelated: [APP-abcd0, APP-aced, APP-abcd1]",
        "",
    );
    let file = task(
        "title: First\nrelated: [APP-ad00, APP-abcd, APP-abcd1, APP-ad00]",
        "",
    );
    let context = PageContext {
        kind: PageKind::Task,
        base: PageKeys {
            tasks: &base_keys,
            identities: &[],
        },
        tip: PageKeys {
            tasks: &tip_keys,
            identities: &[],
        },
        tip_fields: &Default::default(),
        alternate: None,
        vocabulary: &Vocabulary::format_1(),
    };

    let expected = [(retained, false), (added, true)].map(|(peer, held)| Assignment::Relation {
        relation: Relation {
            relation: "related".parse().unwrap(),
            peer,
        },
        held,
    });
    assert_eq!(
        trail_drift::compare(&file, &base, &tip, &context)
            .unwrap()
            .assignments,
        expected
    );
}

#[test]
fn a_placement_edit_is_held_as_one_change() {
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
            HeldReason::Placement
        );
    }
    let child_text = base_text.replace("kind: TASK", "kind: SUBTASK\nparent: APP-abcd");
    let child = read(&child_text);
    let without_parent = read(&child_text.replace("parent: APP-abcd\n", ""));
    assert_eq!(
        compare(&without_parent, &child, &child).unwrap_err(),
        HeldReason::Placement
    );
}

#[test]
fn identity_fields_import_ids_and_do_not_reimport_changed_labels() {
    let alice = id("abcd");
    let bob = id("bb00");
    let carol = id("ca00");
    let identities = [
        IdentityKey {
            id: alice,
            name: Some("Alice"),
            aliases: &["Ali"],
        },
        IdentityKey {
            id: bob,
            name: Some("Bob"),
            aliases: &[],
        },
        IdentityKey {
            id: carol,
            name: Some("Carol"),
            aliases: &[],
        },
        IdentityKey {
            id: id("abce"),
            name: Some("Alice"),
            aliases: &[],
        },
    ];
    let no_tasks = BoardKeys::new(&[], Default::default());
    let context = PageContext {
        kind: PageKind::Task,
        base: PageKeys {
            tasks: &no_tasks,
            identities: &identities[..3],
        },
        tip: PageKeys {
            tasks: &no_tasks,
            identities: &identities,
        },
        tip_fields: &Default::default(),
        alternate: None,
        vocabulary: &Vocabulary::format_1(),
    };
    let base = task("title: First\nreporter: Alice\nassignee: Bob", "");
    let tip = task("title: First\nreporter: Alice (abcd)\nassignee: Bob", "");
    let file = task("title: First\nreporter: Ali\nassignee: Carol (ca)", "");

    assert_eq!(
        trail_drift::compare(&file, &base, &tip, &context)
            .unwrap()
            .assignments,
        [Assignment::Field {
            field: "assignee".parse().unwrap(),
            value: Value::String(carol.to_string())
        }]
    );
}

#[test]
fn project_details_can_be_edited_but_the_key_is_held() {
    let text = "---\nkey: APP\nname: Application\ncreated_at: 2026-12-02T00:00:00.000Z\nupdated_at: 2026-12-02T00:00:00.000Z\n---\n";
    let base = read(text);
    let new_name = read(&text.replace("name: Application", "name: Program"));
    let new_key = read(&text.replace("key: APP", "key: XYZ"));
    let no_tasks = BoardKeys::new(&[], Default::default());
    let keys = PageKeys {
        tasks: &no_tasks,
        identities: &[],
    };
    let context = PageContext {
        kind: PageKind::Project,
        base: keys,
        tip: keys,
        tip_fields: &Default::default(),
        alternate: None,
        vocabulary: &Vocabulary::format_1(),
    };

    assert_eq!(
        trail_drift::compare(&new_key, &base, &base, &context).unwrap_err(),
        HeldReason::ProjectKey
    );
    assert_eq!(
        trail_drift::compare(&new_name, &base, &base, &context)
            .unwrap()
            .assignments,
        [Assignment::Field {
            field: "name".parse().unwrap(),
            value: Value::String("Program".into())
        }]
    );
}

#[test]
fn changed_vocabulary_values_must_be_valid_and_are_stored_in_their_standard_form() {
    let base = page("Original", "MEDIUM");
    let invalid = page("Edited", "Urgent");
    let low = page("Original", "low");
    let already_low = page("Original", "LOW");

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
fn closing_a_task_with_a_hand_edit_needs_a_valid_resolution() {
    let base = task("title: First\nstatus: IN PROGRESS", "");
    let closed = task("title: First\nstatus: COMPLETE", "");
    let resolved = task("title: First\nstatus: COMPLETE\nresolution: DONE", "");

    assert!(compare(&closed, &base, &base).is_err());
    assert_eq!(compare(&resolved, &base, &base).unwrap().len(), 2);

    let reopened = task("title: First\nstatus: IN PROGRESS\nresolution: DONE", "");
    let cleared = task("title: First\nstatus: IN PROGRESS\nresolution: null", "");
    assert_eq!(
        compare(&reopened, &resolved, &resolved).unwrap_err(),
        HeldReason::Resolution(trail_task::Error::ResolutionOnOpenTask)
    );
    assert_eq!(compare(&cleared, &resolved, &resolved).unwrap().len(), 2);
}

#[test]
fn only_an_unambiguous_identity_or_null_can_replace_a_reference() {
    let identities = ["abcd", "abce"].map(|prefix| IdentityKey {
        id: id(prefix),
        name: Some("Alice"),
        aliases: &[],
    });
    let no_tasks = BoardKeys::new(&[], Default::default());
    let keys = PageKeys {
        tasks: &no_tasks,
        identities: &identities,
    };
    let context = PageContext {
        kind: PageKind::Task,
        base: keys,
        tip: keys,
        tip_fields: &Default::default(),
        alternate: None,
        vocabulary: &Vocabulary::format_1(),
    };
    let with_assignee = |value| task(&format!("title: First\nassignee: {value}"), "");
    let assignee: trail_payload::FieldName = "assignee".parse().unwrap();
    let base = with_assignee("Unknown old data");
    let compare = |file| trail_drift::compare(&with_assignee(file), &base, &base, &context);

    for (input, expected) in [
        ("Alice", HeldReason::AmbiguousIdentity("Alice".into())),
        ("Missing", HeldReason::UnknownIdentity("Missing".into())),
        ("42", HeldReason::IdentityValue(assignee.clone())),
    ] {
        assert_eq!(compare(input).unwrap_err(), expected);
    }
    let full = identities[0].id.to_string();
    for (input, value) in [
        ("null", Value::Null),
        (full.as_str(), Value::String(full.clone())),
    ] {
        assert_eq!(
            compare(input).unwrap().assignments,
            [Assignment::Field {
                field: assignee.clone(),
                value
            }]
        );
    }
}

#[test]
fn an_edited_body_cannot_store_a_carriage_return() {
    let base = task("title: First", "Original body");
    let edited = task("title: Edited", "A broken\r line ending");

    assert_eq!(
        compare(&edited, &base, &base).unwrap_err(),
        HeldReason::Body(trail_task::Error::Body)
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
        HeldReason::ConflictBlock
    );
    let plain = page("Edited", "LOW");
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
fn replacing_a_placement_block_is_held_as_a_move() {
    let base = read(
        "---\ntitle: First\n<<<<<<< conflict placement: side 1 of 2\nproject: APP\nkind: BUG\n||||||| base\nproject: APP\nkind: TASK\n=======\nproject: WEB\nkind: TASK\n>>>>>>> conflict placement: side 2 of 2\ncreated_at: 2026-12-02T00:00:00.000Z\nupdated_at: 2026-12-02T00:00:00.000Z\n---\n",
    );
    let edited = task("title: First", "");

    assert_eq!(
        plan(&edited, &base, &edited).unwrap_err(),
        HeldReason::Placement
    );
}

#[test]
fn replacing_a_project_key_block_is_held_as_a_rename() {
    let times = "created_at: 2026-12-02T00:00:00.000Z\nupdated_at: 2026-12-02T00:00:00.000Z";
    let base = read(&format!(
        "---\n<<<<<<< conflict field key: side 1 of 2\nkey: APP\n||||||| base\nkey: AAA\n=======\nkey: WEB\n>>>>>>> conflict field key: side 2 of 2\nname: App\n{times}\n---\n"
    ));
    let edited = read(&format!("---\nkey: APP\nname: App\n{times}\n---\n"));
    let no_keys = BoardKeys::new(&[], Default::default());
    let keys = PageKeys {
        tasks: &no_keys,
        identities: &[],
    };
    let context = PageContext {
        kind: PageKind::Project,
        base: keys,
        tip: keys,
        tip_fields: &Default::default(),
        alternate: None,
        vocabulary: &Vocabulary::format_1(),
    };

    assert_eq!(
        trail_drift::compare(&edited, &base, &edited, &context).unwrap_err(),
        HeldReason::ProjectKey
    );
}

fn fields(page: &Page) -> std::collections::BTreeMap<trail_payload::FieldName, Value> {
    page.frontmatter
        .iter()
        .filter_map(|(name, entry)| match entry {
            trail_page::Entry::Value(value) => Some((name.as_str().parse().ok()?, value.clone())),
            trail_page::Entry::List(_) => None,
        })
        .collect()
}

fn id(prefix: &str) -> EntityId {
    format!("{prefix:0<52}").parse().unwrap()
}
