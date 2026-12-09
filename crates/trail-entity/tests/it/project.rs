use trail_entity::Project;
use trail_jcs::Value;
use trail_op::EntityType;
use trail_project::Draft;
use trail_schema::{Schema, fields};

use crate::support::{changed, created, ordered, set};

fn draft() -> Draft {
    Draft::new("APP".parse().unwrap(), "App".parse().unwrap(), None, None)
}

#[test]
fn a_new_project_is_read_with_each_value_as_its_type() {
    let schema = Schema::format_1();
    let record = created(EntityType::Project, draft().create());
    let entity = record.entity();

    let read = trail_entity::project(&schema, entity, ordered([record])).unwrap();
    let checked = read.log.typed();

    assert_eq!(checked.fields().key.as_str(), "APP");
    assert_eq!(checked.fields().name.as_str(), "App");
    assert_eq!(
        read.entity,
        Project {
            id: entity,
            key: "APP".parse().unwrap(),
            name: "App".parse().unwrap(),
            description: None,
            when_to_read: None,
            status: None,
            body: String::new(),
            created_at: 1000_u64.try_into().unwrap(),
            updated_at: 1000_u64.try_into().unwrap(),
        }
    );
}

#[test]
fn a_project_is_read_with_the_values_that_it_may_have() {
    let schema = Schema::format_1();
    let create = created(
        EntityType::Project,
        Draft::new(
            "APP".parse().unwrap(),
            "App".parse().unwrap(),
            Some("Short".parse().unwrap()),
            Some("Often".parse().unwrap()),
        )
        .create(),
    );
    let status = changed(
        &create,
        2,
        set(fields::STATUS, Value::String("paused".into())),
    );

    let project = trail_entity::project(&schema, create.entity(), ordered([create, status]))
        .unwrap()
        .entity;

    assert_eq!(project.description, Some("Short".parse().unwrap()));
    assert_eq!(project.when_to_read, Some("Often".parse().unwrap()));
    assert_eq!(
        project.status,
        Some(schema.parse_project_status("paused").unwrap())
    );
}
