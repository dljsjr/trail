use trail_entity::{Placement, Task};
use trail_jcs::Value;
use trail_op::EntityType;
use trail_payload::{Conflict, ConflictPart, Relation, RelationType, encode_concurrent_conflict};
use trail_recovery::Recover;
use trail_schema::{LogError, Schema, UNASSIGNED, fields};
use trail_task::{Draft, Parent};

use crate::support::{add, changed, created, id, merged, ordered, remove, set};

fn draft() -> Draft {
    Draft {
        title: "Café".parse().unwrap(),
        kind: None,
        priority: None,
        body: Some("Body\n".parse().unwrap()),
    }
}

#[test]
fn a_new_task_is_read_with_each_value_as_its_type() {
    let schema = Schema::format_1();
    let create = draft().create(&schema, id(1), None, id(2)).unwrap();
    let record = created(EntityType::Task, create);
    let entity = record.entity();

    let read = trail_entity::task(&schema, entity, ordered([record])).unwrap();

    assert_eq!(
        read.entity,
        Task {
            id: entity,
            placement: Placement {
                project: id(1),
                kind: schema.parse_task_kind("task").unwrap(),
                parent: None,
            },
            title: "Café".parse().unwrap(),
            status: schema.parse_task_status("not started").unwrap(),
            priority: schema.parse_task_priority("medium").unwrap(),
            resolution: None,
            assignee: UNASSIGNED,
            reporter: id(2),
            legacy_keys: None,
            body: "Body\n".to_owned(),
            relations: Default::default(),
            conflicts: Vec::new(),
            created_at: 1000_u64.try_into().unwrap(),
            updated_at: 1000_u64.try_into().unwrap(),
        }
    );
    assert_eq!(read.log.log().entity(), entity);
}

#[test]
fn a_task_is_read_with_the_values_that_it_may_have() {
    let schema = Schema::format_1();
    let kind = schema.parse_task_kind("task").unwrap();
    let parent = Parent {
        id: id(3),
        project: id(1),
        kind: &kind,
    };
    let mut draft = draft();
    draft.kind = Some(schema.parse_task_kind("subtask").unwrap());
    let create = created(
        EntityType::Task,
        draft.create(&schema, id(1), Some(parent), id(2)).unwrap(),
    );
    let resolution = changed(
        &create,
        2,
        set(fields::RESOLUTION, Value::String("WONTFIX".into())),
    );
    let legacy = changed(
        &create,
        3,
        set(
            fields::LEGACY_KEYS,
            Value::Array(vec![Value::String("APP-12".into())]),
        ),
    );

    let task = trail_entity::task(
        &schema,
        create.entity(),
        ordered([create, resolution, legacy]),
    )
    .unwrap()
    .entity;

    assert_eq!(task.placement.parent, Some(id(3)));
    assert_eq!(
        task.resolution,
        Some(schema.parse_task_resolution("wontfix").unwrap())
    );
    assert_eq!(task.legacy_keys, Some(vec!["APP-12".to_owned()]));
    assert_eq!(task.updated_at, 3000_u64.try_into().unwrap());
}

#[test]
fn a_task_holds_its_relations_by_type_and_its_open_conflicts() {
    let schema = Schema::format_1();
    let create = created(
        EntityType::Task,
        draft().create(&schema, id(1), None, id(2)).unwrap(),
    );
    let (blocked_by, related) = (
        schema.parse_relation_type("blocked_by").unwrap(),
        schema.parse_relation_type("related").unwrap(),
    );
    let relation = |kind: &RelationType, peer| Relation {
        relation: kind.clone(),
        peer,
    };
    let records = [
        changed(&create, 2, add(relation(&blocked_by, id(5)))),
        changed(&create, 3, add(relation(&blocked_by, id(4)))),
        changed(&create, 4, add(relation(&related, id(6)))),
        changed(&create, 5, add(relation(&related, id(7)))),
        changed(&create, 6, remove(relation(&related, id(7)))),
    ];
    let ours = changed(&create, 7, set(fields::TITLE, Value::String("Ours".into())));
    let theirs = changed(
        &create,
        8,
        set(fields::TITLE, Value::String("Theirs".into())),
    );
    let conflict = merged(
        &create,
        9,
        encode_concurrent_conflict(
            create.entity(),
            &Conflict {
                parents: vec![ours.id(), theirs.id()],
                base: create.id(),
                part: ConflictPart::Field(fields::TITLE),
            },
        )
        .unwrap(),
    );
    let observation = conflict.id();
    let entity = create.entity();
    let log = [create]
        .into_iter()
        .chain(records)
        .chain([ours, theirs, conflict]);

    let task = trail_entity::task(&schema, entity, ordered(log))
        .unwrap()
        .entity;

    assert_eq!(
        task.relations,
        [
            (blocked_by, [id(4), id(5)].into()),
            (related, [id(6)].into()),
        ]
        .into()
    );
    let open: Vec<_> = task.conflicts.iter().map(|conflict| conflict.id).collect();
    assert_eq!(open, [observation]);
}

#[test]
fn a_history_that_the_schema_refuses_isnt_read() {
    let schema = Schema::format_1();
    let create = created(
        EntityType::Task,
        draft().create(&schema, id(1), None, id(2)).unwrap(),
    );
    let wrong = changed(
        &create,
        2,
        set(fields::STATUS, Value::String("done".into())),
    );
    let (entity, operation) = (create.entity(), wrong.id());

    let error = trail_entity::task(&schema, entity, ordered([create, wrong])).unwrap_err();

    assert_eq!(
        error.to_string(),
        format!("Trail data is damaged: the history of item {entity} isn't valid")
    );
    assert_eq!(error.recovery(), None);
    assert!(matches!(
        error,
        trail_entity::Error::Log {
            source: LogError::InvalidOperation { operation: refused, .. },
            ..
        } if refused == operation
    ));
}
