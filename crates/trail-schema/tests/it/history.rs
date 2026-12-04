use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_nonce::Nonce;
use trail_op::{
    Author, CanonicalObject, EntityType, OpKind, Operation, OperationData, Origin, Record, Subject,
};
use trail_payload::{
    Assignment, Conflict, ConflictPart, Create, Part, Placement, Relation, Resolution, Resolve,
    Target, encode_concurrent_conflict, encode_create, encode_relation, encode_resolve,
    encode_set_field, encode_unset_field,
};
use trail_schema::{FieldError, LogError, Schema, fields::Form};

fn id(seed: u8) -> EntityId {
    OpId::of(&[seed]).into()
}

fn task() -> Record {
    let reporter = id(0);
    task_create(&format!(
        r#"{{"title":"A task","priority":"HIGH","reporter":"{reporter}","status":"NOT STARTED"}}"#
    ))
}

fn task_create(fields: &str) -> Record {
    create(EntityType::Task, fields)
}

fn create(ty: EntityType, fields: &str) -> Record {
    let Value::Object(fields) = trail_jcs::parse(fields.as_bytes()).unwrap() else {
        panic!("expected an object of fields");
    };
    let fields = fields
        .iter()
        .map(|(field, value)| (field.parse().unwrap(), value.clone()))
        .collect();
    make_create(ty, fields, "TASK")
}

fn make_create(
    ty: EntityType,
    fields: std::collections::BTreeMap<trail_payload::FieldName, Value>,
    kind: &str,
) -> Record {
    let placement = (ty == EntityType::Task).then(|| Placement {
        kind: kind.into(),
        parent: None,
        project: id(1),
    });
    let payload = encode_create(Create {
        fields,
        body: String::new(),
        placement,
    })
    .unwrap();
    operation(ty, Subject::Create, OpKind::Create, 1, payload)
}

fn change(create: &Record, kind: OpKind, payload: CanonicalObject) -> Record {
    operation(
        create.entity_type(),
        Subject::Change(create.entity()),
        kind,
        2,
        payload,
    )
}

fn operation(
    ty: EntityType,
    subject: Subject,
    kind: OpKind,
    lamport: u64,
    payload: CanonicalObject,
) -> Record {
    Operation::new(
        ty,
        kind,
        subject,
        Origin::Command {
            nonce: Nonce::generate(),
            author: Author::Identity(id(0)),
        },
        OperationData {
            lamport: lamport.try_into().unwrap(),
            resolves: Default::default(),
            ts: 1_u64.try_into().unwrap(),
            payload,
        },
    )
    .unwrap()
    .encode()
    .unwrap()
}

#[test]
fn create_rejects_fields_outside_its_entity_type() {
    let schema = Schema::format_1();
    let reporter = id(0);
    for field in ["unknown", "email"] {
        let record = task_create(&format!(
            r#"{{"{field}":"value","priority":"HIGH","reporter":"{reporter}","status":"NOT STARTED","title":"A task"}}"#
        ));
        let operation = record.id();
        assert!(matches!(
            schema.read_log(EntityType::Task, operation.into(), [record]),
            Err(LogError::InvalidOperation { operation: actual, source: FieldError::Unknown(name) })
                if actual == operation && name.as_str() == field
        ));
    }
}

#[test]
fn creates_require_each_field_designated_for_the_entity_type() {
    let schema = Schema::format_1();
    let reporter = id(0);
    let cases = [
        (
            EntityType::Task,
            task_create(&format!(
                r#"{{"priority":"HIGH","reporter":"{reporter}","status":"NOT STARTED"}}"#
            )),
            "title",
        ),
        (
            EntityType::Task,
            task_create(&format!(
                r#"{{"title":"A task","reporter":"{reporter}","status":"NOT STARTED"}}"#
            )),
            "priority",
        ),
        (
            EntityType::Task,
            task_create(r#"{"title":"A task","priority":"HIGH","status":"NOT STARTED"}"#),
            "reporter",
        ),
        (
            EntityType::Task,
            task_create(&format!(
                r#"{{"title":"A task","priority":"HIGH","reporter":"{reporter}"}}"#
            )),
            "status",
        ),
        (
            EntityType::Project,
            create(EntityType::Project, r#"{"name":"App"}"#),
            "key",
        ),
        (
            EntityType::Project,
            create(EntityType::Project, r#"{"key":"APP"}"#),
            "name",
        ),
        (
            EntityType::Identity,
            create(EntityType::Identity, r#"{"email":"someone@example.com"}"#),
            "name",
        ),
    ];
    for (ty, record, field) in cases {
        let operation = record.id();
        assert!(
            matches!(
                schema.read_log(ty, operation.into(), [record]),
                Err(LogError::InvalidOperation { operation: failed, source: FieldError::Missing(ref name) })
                    if failed == operation && name.as_str() == field
            ),
            "{ty:?}: {field}"
        );
    }
}

#[test]
fn supported_fields_reject_stored_values_of_the_wrong_form() {
    let schema = Schema::format_1();
    let reporter = id(0);
    let task = task_create(&format!(
        r#"{{"title":"A task","priority":"HIGH","reporter":"{reporter}","status":"NOT STARTED"}}"#
    ));
    let project = create(EntityType::Project, r#"{"name":"App","key":"APP"}"#);
    let identity = create(EntityType::Identity, r#"{"name":"Agent"}"#);
    for (initial, field, value) in [
        (&task, "title", r#""""#),
        (&task, "title", r#""two\nlines""#),
        (&task, "status", "false"),
        (&task, "priority", "false"),
        (&task, "resolution", "false"),
        (&task, "assignee", r#""not an identity ID""#),
        (&task, "reporter", "42"),
        (&task, "legacy_key", "[]"),
        (&project, "key", r#""app""#),
        (&project, "name", r#""two\nlines""#),
        (&project, "description", r#""two\rlines""#),
        (&project, "when_to_read", r#""two\nlines""#),
        (&project, "status", "[]"),
        (&identity, "name", "42"),
        (&identity, "email", r#""two\nlines""#),
        (&identity, "aliases", r#""Agent""#),
        (&identity, "aliases", r#"["Agent",17]"#),
        (&identity, "aliases", r#"["Agent","Agent"]"#),
    ] {
        let payload = encode_set_field(
            field.parse().unwrap(),
            trail_jcs::parse(value.as_bytes()).unwrap(),
        )
        .unwrap();
        let change = change(initial, OpKind::SetField, payload);
        let operation = change.id();
        let result = schema.read_log(
            initial.entity_type(),
            initial.entity(),
            [initial.clone(), change],
        );
        assert!(
            matches!(result, Err(LogError::InvalidOperation { operation: failed, source: FieldError::WrongForm { field: name, .. } }) if failed == operation && name.as_str() == field),
            "{field}: {value} was not rejected"
        );
    }
    let create = task_create(&format!(
        r#"{{"title":false,"priority":"HIGH","reporter":"{reporter}","status":"NOT STARTED"}}"#
    ));
    assert!(matches!(
        schema.read_log(EntityType::Task, create.entity(), [create]),
        Err(LogError::InvalidOperation { source: FieldError::WrongForm { field, expected: trail_schema::fields::Form::Title }, .. }) if field.as_str() == "title"
    ));
}

#[test]
fn unsetting_a_required_field_is_corruption() {
    let schema = Schema::format_1();
    let task = task();
    let project = create(EntityType::Project, r#"{"name":"App","key":"APP"}"#);
    let identity = create(EntityType::Identity, r#"{"name":"Agent"}"#);
    for (initial, field) in [
        (&task, "title"),
        (&task, "priority"),
        (&task, "status"),
        (&task, "reporter"),
        (&project, "name"),
        (&project, "key"),
        (&identity, "name"),
    ] {
        let unset = change(
            initial,
            OpKind::UnsetField,
            encode_unset_field(&field.parse().unwrap()).unwrap(),
        );
        let id = unset.id();
        assert!(
            matches!(schema.read_log(initial.entity_type(), initial.entity(), [initial.clone(), unset]),
                Err(LogError::InvalidOperation { operation, .. }) if operation == id),
            "{field} is required"
        );
    }
}

#[test]
fn adding_or_removing_a_relation_requires_a_type_the_schema_knows() {
    let schema = Schema::format_1();
    let task = task();
    let relation = Relation {
        relation: "follows".parse().unwrap(),
        peer: id(2),
    };
    for op in [OpKind::AddRelation, OpKind::RemoveRelation] {
        let payload = encode_relation(relation.clone()).unwrap();
        let changed = change(&task, op, payload);
        assert_rejected(
            &schema,
            &task,
            changed,
            FieldError::UnknownRelation(relation.relation.clone()),
        );
    }
}

#[test]
fn resolve_checks_each_target_and_the_value_it_sets() {
    let schema = Schema::format_1();
    let task = task();
    let entity = task.entity();
    let field = |name: &str| name.parse().unwrap();
    let unknown_relation = Relation {
        relation: "follows".parse().unwrap(),
        peer: id(2),
    };
    let sets = |assignment| Resolution::Sets { entity, assignment };
    let closes = |part| Resolution::Closes(vec![Target { entity, part }]);
    let bad_relation = FieldError::UnknownRelation(unknown_relation.relation.clone());
    for (resolution, expected) in [
        (
            sets(Assignment::Field {
                field: field("unlisted"),
                value: Value::Null,
            }),
            FieldError::Unknown(field("unlisted")),
        ),
        (
            sets(Assignment::Field {
                field: field("title"),
                value: Value::Bool(false),
            }),
            FieldError::WrongForm {
                field: field("title"),
                expected: Form::Title,
            },
        ),
        (
            sets(Assignment::Relation {
                relation: unknown_relation.clone(),
                held: true,
            }),
            FieldError::UnknownRelation(unknown_relation.relation.clone()),
        ),
        (
            closes(Part::Field(field("email"))),
            FieldError::Unknown(field("email")),
        ),
        (closes(Part::Relation(unknown_relation)), bad_relation),
    ] {
        let payload = encode_resolve(&Resolve {
            parents: vec![],
            resolution,
        })
        .unwrap();
        let changed = change(&task, OpKind::Resolve, payload);
        assert_rejected(&schema, &task, changed, expected);
    }
}

#[test]
fn conflict_targets_cannot_name_a_field_of_another_entity_type() {
    let schema = Schema::format_1();
    let task = task();
    let entity = task.entity();
    let field: trail_payload::FieldName = "email".parse().unwrap();
    let side = |lamport, text: &str| {
        operation(
            EntityType::Task,
            Subject::Change(entity),
            OpKind::SetField,
            lamport,
            encode_set_field(field.clone(), Value::String(text.to_owned())).unwrap(),
        )
    };
    let sides = [side(3, "first"), side(4, "second")];
    let conflict = change(
        &task,
        OpKind::Conflict,
        encode_concurrent_conflict(
            entity,
            &Conflict {
                parents: sides.iter().map(Record::id).collect(),
                base: task.id(),
                part: ConflictPart::Field(field),
            },
        )
        .unwrap(),
    );
    let operation = conflict.id();
    assert!(
        matches!(schema.read_log(EntityType::Task, entity, [task, conflict].into_iter().chain(sides)),
        Err(LogError::InvalidOperation { operation: failed, source: FieldError::Unknown(field) })
            if failed == operation && field.as_str() == "email")
    );
}

#[test]
fn stored_vocabularies_require_exact_members_not_normalized_user_spellings() {
    let schema = Schema::format_1();
    let reporter = id(0);
    let task = task_create(&format!(
        r#"{{"title":"A task","priority":"HIGH","reporter":"{reporter}","status":"NOT STARTED"}}"#
    ));
    let project = create(EntityType::Project, r#"{"name":"App","key":"APP"}"#);
    for (initial, field, text, expected) in [
        (&task, "status", "not_started", Form::TaskStatus),
        (&task, "priority", "high", Form::TaskPriority),
        (&task, "resolution", "done", Form::TaskResolution),
        (&project, "status", "ACTIVE", Form::ProjectStatus),
    ] {
        let field: trail_payload::FieldName = field.parse().unwrap();
        let payload = encode_set_field(field.clone(), Value::String(text.into())).unwrap();
        let changed = change(initial, OpKind::SetField, payload);
        assert_rejected(
            &schema,
            initial,
            changed,
            FieldError::WrongForm { field, expected },
        );
    }
    let invalid_kind = make_create(
        EntityType::Task,
        [
            ("title", "A task".to_owned()),
            ("status", "NOT STARTED".into()),
            ("reporter", reporter.to_string()),
            ("priority", "HIGH".into()),
        ]
        .into_iter()
        .map(|(name, text)| (name.parse().unwrap(), Value::String(text)))
        .collect(),
        "task",
    );
    assert!(matches!(
        schema.read_log(EntityType::Task, invalid_kind.entity(), [invalid_kind]),
        Err(LogError::InvalidOperation { source: FieldError::UnknownKind(kind), .. }) if kind == "task"
    ));
}

fn assert_rejected(schema: &Schema, initial: &Record, changed: Record, error: FieldError) {
    let changed_id = changed.id();
    let got = schema.read_log(
        initial.entity_type(),
        initial.entity(),
        [initial.clone(), changed],
    );
    let Err(LogError::InvalidOperation { operation, source }) = got else {
        panic!("expected invalid operation {changed_id}: {error}");
    };
    assert_eq!(operation, changed_id);
    assert_eq!(source, error);
}
