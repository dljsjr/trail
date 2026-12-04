use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_nonce::Nonce;
use trail_op::{
    Author, CanonicalObject, EntityType, OpKind, Operation, OperationData, Origin, Record, Subject,
};
use trail_payload::{Create, Placement, encode_create, encode_set_field};
use trail_schema::{FieldError, LogError, Schema};

fn id(seed: u8) -> EntityId {
    OpId::of(&[seed]).into()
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
    let placement = (ty == EntityType::Task).then(|| Placement {
        kind: "TASK".into(),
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
            matches!(result, Err(LogError::InvalidOperation { operation: failed, .. }) if failed == operation),
            "{field}: {value} was not rejected"
        );
    }
    let create = task_create(&format!(
        r#"{{"title":false,"priority":"HIGH","reporter":"{reporter}","status":"NOT STARTED"}}"#
    ));
    assert!(matches!(
        schema.read_log(EntityType::Task, create.entity(), [create]),
        Err(LogError::InvalidOperation { .. })
    ));
}
