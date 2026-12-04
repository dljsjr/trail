// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::panic, clippy::unwrap_used)]

use trail_schema::Schema;

mod history;

#[test]
fn parsers_reject_words_outside_the_requested_set() {
    let schema = Schema::format_1();

    assert_eq!(
        schema.parse_task_status("Done").unwrap_err().to_string(),
        "must be NOT STARTED, IN PROGRESS, NEEDS REVIEW, or COMPLETE"
    );
    assert!(schema.parse_task_kind("issue").is_err());
    assert!(schema.parse_task_priority("urgent").is_err());
    assert!(schema.parse_task_resolution("COMPLETE").is_err());
    assert!(schema.parse_project_status("IN PROGRESS").is_err());
    assert!(schema.parse_relation_type("blocked").is_err());
}

#[test]
fn only_stored_members_of_the_closed_set_are_closed() {
    let schema = Schema::format_1();

    assert!(schema.is_closed(schema.stored_task_status("COMPLETE").unwrap()));
    for word in ["NEEDS REVIEW", "complete", "CANCELLED"] {
        let status = schema.stored_task_status(word);
        assert!(
            !status.is_some_and(|status| schema.is_closed(status)),
            "{word:?} is open"
        );
    }
}

#[test]
fn accepts_the_same_unicode_case_variants_as_the_legacy_cli() {
    let schema = Schema::format_1();
    assert_eq!(
        schema.parse_task_status("needſ_review").unwrap().as_str(),
        "NEEDS REVIEW"
    );
}

#[test]
fn parsers_accept_case_and_space_variants_and_return_canonical_words() {
    let schema = Schema::format_1();

    assert_eq!(
        schema.parse_task_status("Needs_Review").unwrap().as_str(),
        "NEEDS REVIEW"
    );
    assert_eq!(schema.parse_task_kind("bug").unwrap().as_str(), "BUG");
    assert_eq!(schema.parse_task_priority("high").unwrap().as_str(), "HIGH");
    assert_eq!(
        schema.parse_task_resolution("wontfix").unwrap().as_str(),
        "WONTFIX"
    );
    assert_eq!(
        schema.parse_project_status("ACTIVE").unwrap().as_str(),
        "active"
    );
    assert_eq!(
        schema.parse_relation_type("BLOCKED BY").unwrap().as_str(),
        "blocked_by"
    );
}

#[test]
fn format_1_gives_its_rules_typed_roles_from_the_vocabulary() {
    let schema = Schema::format_1();
    assert_eq!(
        schema.initial_status(),
        &schema.parse_task_status("NOT STARTED").unwrap()
    );
    assert_eq!(
        schema.pickup_status(),
        &schema.parse_task_status("IN PROGRESS").unwrap()
    );
    assert_eq!(
        schema.closed_status(),
        &schema.parse_task_status("COMPLETE").unwrap()
    );
    assert_eq!(
        schema.default_task_priority(),
        &schema.parse_task_priority("MEDIUM").unwrap()
    );
    assert_eq!(
        schema.default_task_kind(false),
        &schema.parse_task_kind("TASK").unwrap()
    );
    assert_eq!(
        schema.default_task_kind(true),
        &schema.parse_task_kind("SUBTASK").unwrap()
    );
    assert!(schema.is_subtask(schema.default_task_kind(true)));
    assert!(!schema.is_subtask(schema.default_task_kind(false)));
}

#[test]
fn format_1_accepts_each_builtin_word() {
    let schema = Schema::format_1();

    for value in ["NOT STARTED", "IN PROGRESS", "NEEDS REVIEW", "COMPLETE"] {
        assert_eq!(schema.parse_task_status(value).unwrap().as_str(), value);
    }
    for value in ["TASK", "BUG", "SUBTASK"] {
        assert_eq!(schema.parse_task_kind(value).unwrap().as_str(), value);
    }
    for value in ["LOW", "MEDIUM", "HIGH"] {
        assert_eq!(schema.parse_task_priority(value).unwrap().as_str(), value);
    }
    for value in ["DONE", "WONTFIX"] {
        assert_eq!(schema.parse_task_resolution(value).unwrap().as_str(), value);
    }
    for value in ["active", "paused", "archived"] {
        assert_eq!(schema.parse_project_status(value).unwrap().as_str(), value);
    }
    for value in ["blocked_by", "depends_on", "related"] {
        assert_eq!(schema.parse_relation_type(value).unwrap().as_str(), value);
    }
}
