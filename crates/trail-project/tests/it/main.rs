use trail_jcs::Value;
use trail_project::{Draft, FieldValueError, read_field};
use trail_vocab::Vocabulary;

#[test]
fn only_the_required_project_fields_refuse_null() {
    let vocabulary = Vocabulary::format_1();
    for required in ["key", "name"] {
        assert_eq!(
            read_field(&required.parse().unwrap(), &Value::Null, &vocabulary),
            Err(FieldValueError::Required)
        );
    }
    for optional in ["description", "when_to_read", "status"] {
        assert_eq!(
            read_field(&optional.parse().unwrap(), &Value::Null, &vocabulary),
            Ok(Value::Null)
        );
    }
}

#[test]
fn creates_a_project_with_key_name_and_typed_optional_fields() {
    let draft = Draft::new(
        "APP".parse().unwrap(),
        "App".parse().unwrap(),
        Some("Test project".parse().unwrap()),
        Some("Tests".parse().unwrap()),
        Some(
            Vocabulary::format_1()
                .parse_project_status("ACTIVE")
                .unwrap(),
        ),
    );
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
