//! Markdown drafts that Trail can't apply.

mod rules;

use std::fs;

use crate::{
    Trail,
    task_files::{edit_to, saved_draft},
};

fn repository() -> Trail {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    trail
}

fn new_task(trail: &Trail, title: &str) -> String {
    trail.json(&["task", "create", "-p", "APP", "-t", title])["key"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn history_length(trail: &Trail, key: &str) -> usize {
    trail
        .json(&["task", "history", key])
        .as_array()
        .unwrap()
        .len()
}

#[test]
fn a_draft_that_cant_be_parsed_is_kept_without_a_write() {
    let trail = repository();
    let key = new_task(&trail, "First");
    let written = trail.ok(&["md", "show", &key]);

    let run = edit_to(&trail, &key, "invalid page");

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr
            .contains("Caused by: The file doesn't start with a `---` line"),
        "{}",
        run.stderr
    );
    assert_eq!(
        fs::read_to_string(saved_draft(&run)).unwrap(),
        "invalid page"
    );
    assert_eq!(trail.ok(&["md", "show", &key]), written);
    assert_eq!(history_length(&trail, &key), 1);
    assert_eq!(trail.json(&["task", "show", &key])["priority"], "MEDIUM");

    trail.ok(&["task", "update", &key, "--priority", "HIGH"]);
}

#[test]
fn a_draft_with_a_refused_value_keeps_all_fields_unchanged() {
    let trail = repository();
    let key = new_task(&trail, "First");
    let written = trail.ok(&["md", "show", &key]);
    let edited = written
        .replace("title: First", "title: Edited")
        .replace("priority: MEDIUM", "priority: URGENT");

    let run = edit_to(&trail, &key, &edited);

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert_eq!(run.stdout, "");
    assert!(run.stderr.contains("field `priority`"), "{}", run.stderr);
    assert_eq!(fs::read_to_string(saved_draft(&run)).unwrap(), edited);
    assert_eq!(trail.ok(&["md", "show", &key]), written);
    assert_eq!(history_length(&trail, &key), 1);
}

#[test]
fn an_unknown_task_field_refuses_the_draft_without_a_write() {
    let trail = repository();
    let key = new_task(&trail, "First");
    let written = trail.ok(&["md", "show", &key]);
    let edited = written.replace("title: First\n", "title: First\nmemo: Added\n");
    let refs = || trail.git(&["for-each-ref", "refs/trail/"]);
    let before = refs();

    let run = edit_to(&trail, &key, &edited);

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(run.stdout.is_empty());
    assert!(
        run.stderr.contains("Caused by: Unknown field `memo`"),
        "{}",
        run.stderr
    );
    assert_eq!(fs::read_to_string(saved_draft(&run)).unwrap(), edited);
    assert_eq!(trail.ok(&["md", "show", &key]), written);
    assert_eq!(refs(), before);
}

#[test]
fn a_draft_with_completed_status_needs_a_resolution() {
    let trail = repository();
    let key = new_task(&trail, "First");
    let written = trail.ok(&["md", "show", &key]);
    let edited = written.replace("status: NOT STARTED", "status: COMPLETE");

    let run = edit_to(&trail, &key, &edited);

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(
        run.stderr.contains("A completed task needs a resolution"),
        "{}",
        run.stderr
    );
    assert_eq!(fs::read_to_string(saved_draft(&run)).unwrap(), edited);
    assert_eq!(trail.ok(&["md", "show", &key]), written);
    assert_eq!(history_length(&trail, &key), 1);
}

#[test]
fn a_whole_value_of_null_is_refused_with_how_to_say_what_was_meant() {
    let trail = repository();
    for (line, key, hint) in [
        (
            "title: ~",
            "title",
            "If you meant that text, quote it, such as `\"~\"`. To remove a field that can be left out, delete its line.",
        ),
        (
            "title: Second\ndepends_on:",
            "depends_on",
            "To remove these relations, delete the line or write `[]`.",
        ),
    ] {
        let task = new_task(&trail, "Second");
        let written = trail.ok(&["md", "show", &task]);
        let edited = written.replace("title: Second", line);

        let run = edit_to(&trail, &task, &edited);

        assert_eq!(run.code, 1, "{line}: {}", run.stdout);
        let number = if key == "title" { 2 } else { 3 };
        let path = saved_draft(&run);
        assert_eq!(
            run.stderr,
            format!(
                "Error: Couldn't finish editing task `{task}`\nCaused by: Field `{key}` on line {number} has no value\nHint: {hint}\nFind the draft at {}.\n",
                path.display()
            )
        );
        assert_eq!(fs::read_to_string(path).unwrap(), edited);
    }
}

#[test]
fn a_comment_in_a_title_line_follows_yaml() {
    let trail = repository();
    let key = new_task(&trail, "First");
    let written = trail.ok(&["md", "show", &key]);
    let edited = written.replace("title: First", "title: Fix crash #12");

    let run = edit_to(&trail, &key, &edited);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(trail.json(&["task", "show", &key])["title"], "Fix crash");
    assert!(
        trail
            .ok(&["md", "show", &key])
            .contains("title: Fix crash\n")
    );
}
