use trail_entity::Identity;
use trail_jcs::Value;
use trail_op::EntityType;
use trail_recovery::{Recover, Recovery};
use trail_schema::{Schema, fields};

use crate::support::{changed, created, ordered, set};

fn create() -> trail_payload::Create {
    trail_identity::Identity::from_git_user(Some("Sam".into()), Some("sam@example.com".into()))
        .unwrap()
        .create()
}

#[test]
fn an_identity_is_read_with_each_value_as_its_type() {
    let record = created(EntityType::Identity, create());

    let read =
        trail_entity::identity(&Schema::format_1(), record.entity(), ordered([record])).unwrap();

    assert_eq!(
        read.entity,
        Identity {
            name: "Sam".parse().unwrap(),
            email: Some("sam@example.com".parse().unwrap()),
            aliases: Vec::new(),
        }
    );
}

#[test]
fn an_identity_is_read_with_its_aliases_and_without_an_email_that_it_unset() {
    let create = created(EntityType::Identity, create());
    let aliases = changed(
        &create,
        2,
        set(
            fields::ALIASES,
            Value::Array(vec![Value::String("S".into()), Value::String("sam".into())]),
        ),
    );
    let unset = changed(
        &create,
        3,
        (
            trail_op::OpKind::UnsetField,
            trail_payload::encode_unset_field(&fields::EMAIL).unwrap(),
        ),
    );

    let read = trail_entity::identity(
        &Schema::format_1(),
        create.entity(),
        ordered([create, aliases, unset]),
    )
    .unwrap();
    let checked = read.log.typed();

    assert_eq!(checked.fields().email, None);
    assert_eq!(checked.fields().aliases.as_deref().unwrap(), ["S", "sam"]);
    assert_eq!(read.entity.email, None);
    assert_eq!(read.entity.aliases, ["S", "sam"]);
}

#[test]
fn the_value_of_an_identity_field_is_read_as_the_identity_it_names() {
    let (task, named) = (crate::support::id(1), crate::support::id(2));
    let read = |value| trail_entity::identity_reference(task, &fields::ASSIGNEE, &value);

    assert_eq!(read(Value::String(named.to_string())).unwrap(), named);
    let error = read(Value::String("Sam".into())).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!("Couldn't read the field `assignee` of item {task}")
    );
    assert_eq!(error.recovery(), Some(Recovery::Bug));
}
