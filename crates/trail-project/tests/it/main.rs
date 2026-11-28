use trail_jcs::Value;
use trail_project::Draft;
use trail_vocab::Vocabulary;

#[test]
fn creates_a_project_with_key_name_and_typed_optional_fields() {
    let draft = Draft::new(
        "APP".parse().unwrap(),
        "App".into(),
        Some("Test project".into()),
        Some("Tests".into()),
        Some(
            Vocabulary::format_1()
                .parse_project_status("ACTIVE")
                .unwrap(),
        ),
    )
    .unwrap();
    assert_eq!(draft.key().as_str(), "APP");
    assert_eq!(
        draft.create().fields,
        [
            ("key", "APP"),
            ("name", "App"),
            ("description", "Test project"),
            ("when_to_read", "Tests"),
            ("status", "active"),
        ]
        .map(|(key, value)| (key.parse().unwrap(), Value::String(value.into())))
        .into()
    );
}

#[test]
fn project_fields_must_fit_on_one_line() {
    let key = "APP".parse().unwrap();
    assert!(Draft::new(key, "App\nTools".into(), None, None, None).is_err());
    let key = "APP".parse().unwrap();
    assert!(
        Draft::new(
            key,
            "App".into(),
            Some("Split\rDescription".into()),
            None,
            None
        )
        .is_err()
    );
    let key = "APP".parse().unwrap();
    assert!(Draft::new(key, "App".into(), None, Some("\n".into()), None).is_err());
}
