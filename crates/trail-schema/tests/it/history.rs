use trail_id::{EntityId, OpId};
use trail_op::{EntityType, Record};
use trail_schema::{FieldError, LogError, Schema};

fn id(seed: u8) -> EntityId {
    OpId::of(&[seed]).into()
}

fn task_create(fields: &str) -> Record {
    let project = id(1);
    create(
        EntityType::Task,
        &format!(
            r#"{{"fields":{fields},"placement":{{"kind":"TASK","parent":null,"project":"{project}"}}}}"#
        ),
    )
}

fn create(ty: EntityType, payload: &str) -> Record {
    let author = id(0);
    let ty = ty.as_str();
    record(&format!(
        r#"{{"author":"{author}","lamport":1,"nonce":"00000000000000000000000000","op":"create","payload":{payload},"source":"command","ts":1,"type":"{ty}","v":1}}"#
    ))
}

fn record(json: &str) -> Record {
    let value = trail_jcs::parse(json.as_bytes()).unwrap();
    Record::parse(&trail_jcs::canonicalize(&value).unwrap()).unwrap()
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
            create(EntityType::Project, r#"{"fields":{"name":"App"}}"#),
            "key",
        ),
        (
            EntityType::Project,
            create(EntityType::Project, r#"{"fields":{"key":"APP"}}"#),
            "name",
        ),
        (
            EntityType::Identity,
            create(
                EntityType::Identity,
                r#"{"fields":{"email":"someone@example.com"}}"#,
            ),
            "name",
        ),
    ];
    for (ty, record, field) in cases {
        let operation = record.id();
        let error = schema.read_log(ty, operation.into(), [record]).unwrap_err();
        assert!(
            error.to_string().contains(&operation.to_string()),
            "{error:?}"
        );
        assert_eq!(
            std::error::Error::source(&error).unwrap().to_string(),
            format!("The initial value of field `{field}` is missing")
        );
    }
}
