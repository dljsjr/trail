use trail_keys::{ProjectKey, ResolveError, TaskRef};

#[test]
fn a_bad_task_reference_names_the_forms_that_work() {
    assert_eq!(
        "nope-".parse::<TaskRef>().unwrap_err().to_string(),
        "must be a task key or a task ID"
    );
}

#[test]
fn a_bad_project_key_names_the_rule() {
    assert_eq!(
        "app".parse::<ProjectKey>().unwrap_err().to_string(),
        "must be 2 to 16 uppercase letters or digits, starting with a letter"
    );
}

#[test]
fn a_task_that_is_missing_or_ambiguous_says_so() {
    assert_eq!(
        ResolveError::NotFound("APP-zzzz".to_owned()).to_string(),
        "No task matches `APP-zzzz`"
    );
    let first = "0".repeat(52).parse().unwrap();
    let second = "g".repeat(52).parse().unwrap();
    assert_eq!(
        ResolveError::Ambiguous {
            reference: "a".to_owned(),
            candidates: vec![first, second],
        }
        .to_string(),
        "More than one task matches `a`"
    );
}

#[test]
fn a_reference_with_a_control_character_is_shown_escaped() {
    assert_eq!(
        ResolveError::NotFound("a\nb".to_owned()).to_string(),
        "No task matches `a\\nb`"
    );
    assert_eq!(
        ResolveError::Ambiguous {
            reference: "a\nb".to_owned(),
            candidates: vec![],
        }
        .to_string(),
        "More than one task matches `a\\nb`"
    );
}
