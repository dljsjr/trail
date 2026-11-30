use trail_identity::{Error, Identity, UserSetting};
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

#[test]
fn a_bad_git_user_value_names_the_setting_and_the_fix() {
    let missing = Identity::from_git_user(None, Some("trail@example.com".into())).unwrap_err();
    let multiline =
        Identity::from_git_user(Some("Trail\nUser".into()), Some("trail@example.com".into()))
            .unwrap_err();

    assert!(matches!(missing, Error::GitUser(UserSetting::Name)));
    assert_eq!(missing.to_string(), "Git setting `user.name` isn't set");
    assert_eq!(
        multiline.to_string(),
        "Git setting `user.name` must be a single line"
    );
    assert!(std::error::Error::source(&multiline).is_none());
}
