use trail_vocab::Vocabulary;

#[test]
fn parsers_reject_words_outside_the_requested_set() {
    let vocabulary = Vocabulary::format_1();

    assert_eq!(
        vocabulary
            .parse_task_status("Done")
            .unwrap_err()
            .to_string(),
        "\"Done\" is not a valid task status. Use one of: NOT STARTED, IN PROGRESS, NEEDS REVIEW, COMPLETE."
    );
    assert!(vocabulary.parse_task_kind("issue").is_err());
    assert!(vocabulary.parse_task_priority("urgent").is_err());
    assert!(vocabulary.parse_task_resolution("COMPLETE").is_err());
    assert!(vocabulary.parse_project_status("IN PROGRESS").is_err());
    assert!(vocabulary.parse_relation_type("blocked").is_err());
}

#[test]
fn only_stored_members_of_the_closed_set_are_closed() {
    let vocabulary = Vocabulary::format_1();

    assert!(vocabulary.is_closed(Some("COMPLETE")));
    for status in [
        None,
        Some("NEEDS REVIEW"),
        Some("complete"),
        Some("CANCELLED"),
    ] {
        assert!(!vocabulary.is_closed(status), "{status:?} is open");
    }
}

#[test]
fn accepts_the_same_unicode_case_variants_as_the_legacy_cli() {
    let vocabulary = Vocabulary::format_1();
    assert_eq!(
        vocabulary
            .parse_task_status("needſ_review")
            .unwrap()
            .as_str(),
        "NEEDS REVIEW"
    );
}

#[test]
fn parsers_accept_case_and_space_variants_and_return_canonical_words() {
    let vocabulary = Vocabulary::format_1();

    assert_eq!(
        vocabulary
            .parse_task_status("Needs_Review")
            .unwrap()
            .as_str(),
        "NEEDS REVIEW"
    );
    assert_eq!(vocabulary.parse_task_kind("bug").unwrap().as_str(), "BUG");
    assert_eq!(
        vocabulary.parse_task_priority("high").unwrap().as_str(),
        "HIGH"
    );
    assert_eq!(
        vocabulary
            .parse_task_resolution("wontfix")
            .unwrap()
            .as_str(),
        "WONTFIX"
    );
    assert_eq!(
        vocabulary.parse_project_status("ACTIVE").unwrap().as_str(),
        "active"
    );
    assert_eq!(
        vocabulary
            .parse_relation_type("BLOCKED BY")
            .unwrap()
            .as_str(),
        "blocked_by"
    );
}

#[test]
fn format_1_accepts_each_builtin_word() {
    let vocabulary = Vocabulary::format_1();

    for value in ["NOT STARTED", "IN PROGRESS", "NEEDS REVIEW", "COMPLETE"] {
        assert_eq!(vocabulary.parse_task_status(value).unwrap().as_str(), value);
    }
    for value in ["TASK", "BUG", "SUBTASK"] {
        assert_eq!(vocabulary.parse_task_kind(value).unwrap().as_str(), value);
    }
    for value in ["LOW", "MEDIUM", "HIGH"] {
        assert_eq!(
            vocabulary.parse_task_priority(value).unwrap().as_str(),
            value
        );
    }
    for value in ["DONE", "WONTFIX"] {
        assert_eq!(
            vocabulary.parse_task_resolution(value).unwrap().as_str(),
            value
        );
    }
    for value in ["active", "paused", "archived"] {
        assert_eq!(
            vocabulary.parse_project_status(value).unwrap().as_str(),
            value
        );
    }
    for value in ["blocked_by", "depends_on", "related"] {
        assert_eq!(
            vocabulary.parse_relation_type(value).unwrap().as_str(),
            value
        );
    }
}
