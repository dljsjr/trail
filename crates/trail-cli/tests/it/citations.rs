use serde_json::Value;
use trail_id::EntityId;
use trail_op::EntityType;
use trail_store::Store;
use trail_testkit::append_records;

use crate::{
    Trail,
    task_files::{edit_to, saved_draft},
};

fn task_payloads(trail: &Trail, id: &str) -> Vec<Value> {
    let store = Store::open(trail.backend()).unwrap();
    let log = store
        .snapshot()
        .unwrap()
        .log(EntityType::Task, id.parse().unwrap())
        .unwrap()
        .unwrap();
    log.records()
        .iter()
        .map(|record| {
            serde_json::from_slice::<Value>(record.as_bytes()).unwrap()["payload"].clone()
        })
        .collect()
}

#[test]
fn task_create_stores_citations_in_inline_titles_and_block_bodies() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    trail.ok(&["project", "create", "NOTES", "--name", "Notes"]);
    let target = trail.json(&["task", "create", "-p", "APP", "-t", "Target"]);
    let key = target["key"].as_str().unwrap();
    let suffix = key.strip_prefix("APP-").unwrap();
    let short = format!("APP-{}", suffix.chars().next().unwrap());
    let token = format!("<trail:task:{}>", target["id"].as_str().unwrap());
    let title = format!("    {key}");
    let body = format!("    {key}\n\nSee {short}, {key}.");

    let note = trail.json(&[
        "task", "create", "-p", "NOTES", "-t", &title, "--desc", &body,
    ]);

    let payloads = task_payloads(&trail, note["id"].as_str().unwrap());
    assert_eq!(payloads[0]["fields"]["title"], format!("    {token}"));
    assert_eq!(
        payloads[0]["body"],
        format!("    {key}\n\nSee {short}, {token}.")
    );
}

#[test]
fn a_typed_citation_of_a_missing_task_is_stored_and_shown_as_text() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let missing = EntityId::from_bytes([0; 32]);
    let token = format!("<trail:task:{missing}>");
    let title = format!("About {token}");
    let body = format!("See {token}.");
    let note = trail.json(&["task", "create", "-p", "APP", "-t", &title, "--desc", &body]);
    let note = note["id"].as_str().unwrap();

    let shown = trail.json(&["task", "show", note]);
    let updated = trail.json(&["task", "update", note, "--priority", "HIGH"]);

    let payloads = task_payloads(&trail, note);
    assert_eq!(payloads[0]["fields"]["title"], title);
    assert_eq!(payloads[0]["body"], body);
    for output in [shown, updated] {
        assert_eq!(output["title"], title);
        assert_eq!(output["body"], body);
    }
}

#[test]
fn task_write_results_show_keys_instead_of_stored_tokens() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    trail.ok(&["project", "create", "NOTES", "--name", "Notes"]);
    let target = trail.json(&["task", "create", "-p", "APP", "-t", "Target"]);
    let key = target["key"].as_str().unwrap();
    let title = format!("About {key}");
    let body = format!("Open {key}.");

    let created = trail.json(&[
        "task", "create", "-p", "NOTES", "-t", &title, "--desc", &body,
    ]);
    let note = created["id"].as_str().unwrap();
    let title_after = format!("Also about {key}");
    let body_after = format!("See {key}.");
    let updated = trail.ok(&[
        "task",
        "update",
        note,
        "-t",
        &title_after,
        "--desc",
        &body_after,
    ]);

    assert_eq!(created["title"], title);
    assert_eq!(created["body"], body);
    assert!(updated.contains(&title_after), "{updated}");
    assert!(updated.contains(&body_after), "{updated}");
    assert!(!updated.contains("<trail:task:"), "{updated}");
}

fn ambiguity(trail: &Trail, template: &str) -> (String, [String; 2]) {
    let store = Store::open(trail.backend()).unwrap();
    let log = store
        .snapshot()
        .unwrap()
        .log(EntityType::Task, template.parse().unwrap())
        .unwrap()
        .unwrap();
    let (pair, ids) = loop {
        let pair = crate::task_files::colliding(log.records().first());
        let mut ids = pair.each_ref().map(|record| record.entity().to_string());
        ids.sort();
        if !template.starts_with(&ids[0][..4]) {
            break (pair, ids);
        }
    };
    let mention = format!("APP-{}", &ids[0][..4]);
    append_records(|| trail.backend(), &pair);
    (mention, ids)
}

#[test]
fn an_ambiguous_mention_refuses_the_whole_update_and_names_its_matches() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let task = trail.json(&["task", "create", "-p", "APP", "-t", "Task"]);
    let id = task["id"].as_str().unwrap();
    let (mention, [first, second]) = ambiguity(&trail, id);
    let before = trail.git(&["rev-parse", "refs/trail/data"]);

    let refused = trail.run(&[
        "task",
        "update",
        id,
        "--desc",
        &format!("See {mention}."),
        "--priority",
        "HIGH",
    ]);

    assert_eq!(refused.code, 1, "{}", refused.stderr);
    assert!(refused.stdout.is_empty());
    assert_eq!(
        refused.stderr,
        format!(
            "Error: More than one task matches `{mention}`\nHint: Use more characters of the ID. These tasks match:\n  {first}\n  {second}\n"
        )
    );
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
}

#[test]
fn markdown_refuses_an_ambiguous_citation_and_keeps_the_draft() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let task = trail.json(&[
        "task", "create", "-p", "APP", "-t", "Note", "--desc", "Body.",
    ]);
    let id = task["id"].as_str().unwrap();
    let (mention, [first, second]) = ambiguity(&trail, id);
    let before = trail.git(&["rev-parse", "refs/trail/data"]);
    let original = trail.ok(&["md", "show", id]);
    let edited = original.replace("\nBody.\n", &format!("\nSee {mention}.\n"));
    assert_ne!(edited, original);

    let refused = edit_to(&trail, id, &edited);

    assert_eq!(refused.code, 1, "{}", refused.stderr);
    assert!(refused.stdout.is_empty());
    assert!(
        refused
            .stderr
            .contains(&format!("More than one task matches `{mention}`")),
        "{}",
        refused.stderr,
    );
    for candidate in [first, second] {
        assert!(
            refused.stderr.contains(&format!("\n  {candidate}\n")),
            "{}",
            refused.stderr
        );
    }
    assert_eq!(
        std::fs::read_to_string(saved_draft(&refused)).unwrap(),
        edited
    );
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
}

#[test]
fn markdown_edits_keep_unchanged_citations_when_their_shown_key_changes() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    trail.ok(&["project", "create", "NOTES", "--name", "Notes"]);
    let target = trail.json(&["task", "create", "-p", "APP", "-t", "Target"]);
    let original = target["key"].as_str().unwrap();
    let title = format!("About {original}");
    let body = format!("See {original}.");
    let note = trail.json(&[
        "task", "create", "-p", "NOTES", "-t", &title, "--desc", &body,
    ]);
    let note = note["id"].as_str().unwrap();
    let before = task_payloads(&trail, note);

    crate::conflicts::edit_markdown(&trail, note, |draft| {
        assert!(draft.contains(&format!("title: {title}\n")), "{draft}");
        assert!(draft.ends_with(&format!("{body}\n")), "{draft}");
        trail.ok(&["project", "update", "APP", "--key", "CORE"]);
        draft
            .replace(
                &format!("title: {title}\n"),
                &format!("title: \"{title}\"\n"),
            )
            .replace("priority: MEDIUM\n", "priority: HIGH\n")
    });

    let after = task_payloads(&trail, note);
    assert_eq!(&after[..before.len()], before);
    assert_eq!(
        &after[before.len()..],
        [serde_json::json!({"field": "priority", "value": "HIGH"})]
    );
    let target = trail.json(&["task", "show", target["id"].as_str().unwrap()]);
    let current = target["key"].as_str().unwrap();
    let shown = trail.json(&["task", "show", note]);
    assert_eq!(shown["title"], format!("About {current}"));
    assert_eq!(shown["body"], format!("See {current}."));
}

#[test]
fn mentions_typed_in_markdown_are_stored_as_citations() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let target = trail.json(&["task", "create", "-p", "APP", "-t", "Target"]);
    let key = target["key"].as_str().unwrap();
    let token = format!("<trail:task:{}>", target["id"].as_str().unwrap());
    trail.ok(&["project", "create", "NOTES", "--name", "Notes"]);
    let note = trail.json(&[
        "task", "create", "-p", "NOTES", "-t", "Note", "--desc", "Body.",
    ]);
    let id = note["id"].as_str().unwrap();
    let before = task_payloads(&trail, id);
    let edited = trail
        .ok(&["md", "show", id])
        .replace("title: Note\n", &format!("title: About {key}\n"))
        .replace("\nBody.\n", &format!("\nSee {key}.\n"));

    let run = edit_to(&trail, id, &edited);

    assert_eq!(run.code, 0, "{}", run.stderr);
    let after = task_payloads(&trail, id);
    assert_eq!(
        &after[before.len()..],
        [
            serde_json::json!({"field": "title", "value": format!("About {token}")}),
            serde_json::json!({"body": format!("See {token}.")}),
        ]
    );
}

#[test]
fn task_history_shows_current_citation_keys_in_past_titles_and_bodies() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    trail.ok(&["project", "create", "NOTES", "--name", "Notes"]);
    let target = trail.json(&["task", "create", "-p", "APP", "-t", "Target"]);
    let original = target["key"].as_str().unwrap();
    let note = trail.json(&[
        "task",
        "create",
        "-p",
        "NOTES",
        "-t",
        &format!("About {original}"),
        "--desc",
        &format!("See {original}."),
    ]);
    let note = note["id"].as_str().unwrap();
    trail.ok(&[
        "task",
        "update",
        note,
        "-t",
        &format!("Also about {original}"),
        "--desc",
        &format!("Read {original}."),
    ]);
    trail.ok(&["project", "update", "APP", "--key", "CORE"]);
    let target = trail.json(&["task", "show", target["id"].as_str().unwrap()]);
    let current = target["key"].as_str().unwrap();

    let history = trail.json(&["task", "history", note]);

    let changes = history.as_array().unwrap();
    let titles = changes
        .iter()
        .filter_map(|change| change["set"]["title"].as_str())
        .collect::<Vec<_>>();
    let bodies = changes
        .iter()
        .filter_map(|change| change["set"]["body"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        titles,
        [format!("About {current}"), format!("Also about {current}")]
    );
    assert_eq!(
        bodies,
        [format!("See {current}."), format!("Read {current}.")]
    );
    let text = trail.ok(&["task", "history", note]);
    assert_eq!(text.matches(current).count(), 4, "{text}");
    assert!(!text.contains("<trail:task:"), "{text}");
}

#[test]
fn current_citations_flow_into_reads_task_files_and_search() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    trail.ok(&["project", "create", "NOTES", "--name", "Notes"]);
    let target = trail.json(&["task", "create", "-p", "APP", "-t", "Target"]);
    let original = target["key"].as_str().unwrap();
    let note = trail.json(&[
        "task",
        "create",
        "-p",
        "NOTES",
        "-t",
        &format!("About {original}"),
        "--desc",
        &format!("Read {original}."),
    ]);
    let id = note["id"].as_str().unwrap();
    let note_key = note["key"].as_str().unwrap();
    let before = task_payloads(&trail, id);

    trail.ok(&["project", "update", "APP", "--key", "CORE"]);

    let target = trail.json(&["task", "show", target["id"].as_str().unwrap()]);
    let current = target["key"].as_str().unwrap();
    let title = format!("About {current}");
    let body = format!("Read {current}.");
    assert_eq!(task_payloads(&trail, id), before);
    let text = trail.ok(&["task", "show", id]);
    assert!(text.contains(&title), "{text}");
    assert!(text.contains(&body), "{text}");
    let shown = trail.json(&["task", "show", id]);
    assert_eq!(shown["title"], title);
    assert_eq!(shown["body"], body);
    let list = trail.ok(&["task", "list", "-p", "NOTES"]);
    assert!(list.contains(&title), "{list}");
    let listed = trail.json(&["task", "list", "-p", "NOTES"]);
    assert_eq!(listed[0]["title"], title);
    assert_eq!(listed[0]["body"], body);
    let markdown = trail.ok(&["md", "show", id]);
    assert!(
        markdown.contains(&format!("title: {title}\n")),
        "{markdown}"
    );
    assert!(markdown.ends_with(&format!("{body}\n")), "{markdown}");
    trail.ok(&["md", "export", "snapshot"]);
    let exported =
        std::fs::read_to_string(trail.dir.join(format!("snapshot/{note_key}.md"))).unwrap();
    assert_eq!(exported, markdown);
    let matches = trail.json(&["task", "list", "-p", "NOTES", "-q", current]);
    assert_eq!(matches[0]["id"], id);
    let matches = trail.json(&[
        "task",
        "list",
        "-p",
        "NOTES",
        "-q",
        &format!("Read {current}"),
        "--regex",
    ]);
    assert_eq!(matches[0]["id"], id);
}

#[test]
fn a_citation_of_a_subtask_follows_its_parent_to_another_project() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    trail.ok(&["project", "create", "CORE", "--name", "Core"]);
    let parent = trail.json(&["task", "create", "-p", "APP", "-t", "Parent"]);
    let parent = parent["id"].as_str().unwrap();
    let child = trail.json(&[
        "task", "create", "-p", "APP", "-t", "Child", "--parent", parent,
    ]);
    let old_key = child["key"].as_str().unwrap();
    let note = trail.json(&[
        "task",
        "create",
        "-p",
        "APP",
        "-t",
        "Note",
        "--desc",
        &format!("See {old_key}."),
    ]);
    let note = note["id"].as_str().unwrap();
    let before = task_payloads(&trail, note);

    trail.ok(&["task", "move", parent, "--project", "CORE"]);

    let moved = trail.json(&["task", "show", child["id"].as_str().unwrap()]);
    let new_key = moved["key"].as_str().unwrap();
    assert!(new_key.starts_with("CORE-"), "{new_key}");
    let shown = trail.json(&["task", "show", note]);
    assert_eq!(shown["body"], format!("See {new_key}."));
    assert_eq!(task_payloads(&trail, note), before);
}

#[test]
fn a_citation_stays_a_token_while_the_task_has_no_display_key() {
    let ours = Trail::initialized();
    ours.ok(&["project", "create", "APP", "--name", "App"]);
    let first = ours.json(&["task", "create", "-p", "APP", "-t", "First"]);
    let second = ours.json(&["task", "create", "-p", "APP", "-t", "Second"]);
    let key = first["key"].as_str().unwrap();
    let first = first["id"].as_str().unwrap();
    let second = second["id"].as_str().unwrap();
    let note = ours.json(&["task", "create", "-p", "APP", "-t", &format!("See {key}")]);
    let note = note["id"].as_str().unwrap();
    let theirs = fork(&ours);
    ours.ok(&["task", "move", first, "--parent", second]);
    theirs.ok(&["task", "move", second, "--parent", first]);
    theirs.ok(&["sync", "--push"]);
    let sync = ours.run(&["sync"]);
    assert_eq!(sync.code, 0, "{}", sync.stderr);

    let target = ours.json(&["task", "show", first]);
    assert_eq!(target["divergent"]["kind"], "parent_cycle");
    let shown = ours.json(&["task", "show", note]);
    assert_eq!(shown["title"], format!("See <trail:task:{first}>"));
}

fn fork(ours: &Trail) -> Trail {
    let remote = ours.fixture.bare_repo("remote");
    ours.git(&["remote", "add", "origin", remote.to_str().unwrap()]);
    ours.ok(&["sync", "--push"]);
    let theirs = Trail::default();
    theirs.git(&["remote", "add", "origin", remote.to_str().unwrap()]);
    theirs.ok(&["sync"]);
    theirs
}

#[test]
fn citation_keys_follow_the_target_in_every_text_conflict_value() {
    let ours = Trail::initialized();
    ours.ok(&["project", "create", "APP", "--name", "App"]);
    ours.ok(&["project", "create", "NOTES", "--name", "Notes"]);
    let target = ours.json(&["task", "create", "-p", "APP", "-t", "Target"]);
    let key = target["key"].as_str().unwrap();
    let title = |side| format!("{side} title cites {key}");
    let body = |side| format!("{side} body cites {key}.");
    let note = ours.json(&[
        "task",
        "create",
        "-p",
        "NOTES",
        "-t",
        &title("Base"),
        "--desc",
        &body("Base"),
    ]);
    let id = note["id"].as_str().unwrap();
    let theirs = fork(&ours);
    for (side, trail) in [("Left", &ours), ("Right", &theirs)] {
        trail.ok(&[
            "task",
            "update",
            id,
            "-t",
            &title(side),
            "--desc",
            &body(side),
        ]);
    }
    theirs.ok(&["sync", "--push"]);
    ours.ok(&["sync"]);

    ours.ok(&["project", "update", "APP", "--key", "CORE"]);

    let target = ours.json(&["task", "show", target["id"].as_str().unwrap()]);
    let current = target["key"].as_str().unwrap();
    let task = ours.json(&["task", "show", id]);
    let conflicts = task["conflicts"].as_array().unwrap();
    let mut expected = Vec::new();
    for (part, label, suffix) in [("field:title", "title", ""), ("body", "body", ".")] {
        let conflict = conflicts
            .iter()
            .find(|conflict| conflict["part"] == part)
            .unwrap();
        let [base, left, right] =
            ["Base", "Left", "Right"].map(|side| format!("{side} {label} cites {current}{suffix}"));
        assert_eq!(conflict["base"], base);
        assert_eq!(conflict["sides"][0]["value"], left);
        assert_eq!(conflict["sides"][1]["value"], right);
        expected.extend([base, left, right]);
    }
    for shown in [ours.ok(&["task", "show", id]), ours.ok(&["md", "show", id])] {
        for value in &expected {
            assert!(shown.contains(value), "Missing {value} in {shown}");
        }
        assert!(!shown.contains("<trail:task:"), "{shown}");
    }
}
