use trail_keys::{ProjectKey, ResolveError, TaskRef};

#[test]
fn a_bad_task_reference_names_the_forms_that_work() {
    assert_eq!(
        "nope-".parse::<TaskRef>().unwrap_err().to_string(),
        "\"nope-\" is not a task key or ID. Use a task key such as APP-9dv4, a task ID, or the first characters of an ID."
    );
}

#[test]
fn a_bad_project_key_names_the_rule() {
    assert_eq!(
        "app".parse::<ProjectKey>().unwrap_err().to_string(),
        "\"app\" is not a valid project key. Use 2 to 16 uppercase letters or digits, and start with a letter."
    );
}

#[test]
fn a_task_that_is_missing_or_ambiguous_says_so() {
    assert_eq!(
        ResolveError::NotFound("APP-zzzz".to_owned()).to_string(),
        "No task matches \"APP-zzzz\". Run `trail task list` to see the tasks."
    );
    let first = "0".repeat(52).parse().unwrap();
    let second = "g".repeat(52).parse().unwrap();
    assert_eq!(
        ResolveError::Ambiguous {
            reference: "a".to_owned(),
            candidates: vec![first, second],
        }
        .to_string(),
        format!(
            "More than one task matches \"a\". Use more characters of the ID. The matches are: {first}, {second}."
        )
    );
}
