use trail_identity::Identity;
use trail_jcs::Value;

#[test]
fn creates_an_identity_from_git_name_and_email() {
    let identity =
        Identity::from_git_user(Some("Trail User".into()), Some("trail@example.com".into()))
            .unwrap();
    let create = identity.create();
    assert_eq!(
        create.fields,
        [
            (
                "email".parse().unwrap(),
                Value::String("trail@example.com".into())
            ),
            ("name".parse().unwrap(), Value::String("Trail User".into())),
        ]
        .into()
    );
    assert_eq!(create.placement, None);
}

#[test]
fn rejects_missing_or_multiline_git_user_values() {
    assert!(Identity::from_git_user(None, Some("trail@example.com".into())).is_err());
    assert!(Identity::from_git_user(Some("Trail User".into()), None).is_err());
    assert!(
        Identity::from_git_user(Some("Trail\nUser".into()), Some("trail@example.com".into()))
            .is_err()
    );
    assert!(
        Identity::from_git_user(
            Some("Trail User".into()),
            Some("trail@example.com\r".into())
        )
        .is_err()
    );
}
