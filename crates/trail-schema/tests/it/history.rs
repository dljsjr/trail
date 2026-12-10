use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_nonce::Nonce;
use trail_op::{
    Author, CanonicalObject, EntityType, OpKind, Operation, OperationData, OrderedRecords, Origin,
    Record, Subject,
};
use trail_payload::{
    Conflict, ConflictPart, Create, Part, Placement, Relation, Resolve, Target,
    encode_concurrent_conflict, encode_create, encode_relation, encode_resolve, encode_set_field,
    encode_unset_field,
};
use trail_schema::{FieldError, LogError, Schema, UNASSIGNED, fields::Form};

#[test]
fn the_reserved_identity_is_the_specified_blake3_digest() {
    let bytes = blake3::hash(b"trail-reserved/1\nunassigned");
    assert_eq!(UNASSIGNED, EntityId::from_bytes(*bytes.as_bytes()));
}

fn ordered(records: impl IntoIterator<Item = Record>) -> OrderedRecords {
    OrderedRecords::new(records).unwrap()
}

fn id(seed: u8) -> EntityId {
    OpId::of(&[seed]).into()
}

fn task() -> Record {
    let reporter = id(0);
    task_create(&format!(
        r#"{{"assignee":"{UNASSIGNED}","title":"A task","priority":"HIGH","reporter":"{reporter}","status":"NOT STARTED"}}"#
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
    let origin = if kind == OpKind::Resolve {
        Origin::Merge
    } else {
        Origin::Command {
            nonce: Nonce::generate().unwrap(),
            author: Author::Identity(id(0)),
        }
    };
    Operation::new(
        ty,
        kind,
        subject,
        origin,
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
            r#"{{"{field}":"value","assignee":"{UNASSIGNED}","priority":"HIGH","reporter":"{reporter}","status":"NOT STARTED","title":"A task"}}"#
        ));
        let operation = record.id();
        assert!(matches!(
            schema.read_log(EntityType::Task, operation.into(), ordered([record])),
            Err(LogError::InvalidOperation { operation: actual, source: FieldError::Unknown(name) })
                if actual == operation && name.as_str() == field
        ));
    }
}

#[test]
fn the_reserved_identity_cannot_have_stored_changes() {
    let payload =
        encode_set_field("name".parse().unwrap(), Value::String("Someone".into())).unwrap();
    let record = operation(
        EntityType::Identity,
        Subject::Change(UNASSIGNED),
        OpKind::SetField,
        2,
        payload,
    );

    let error = Schema::format_1()
        .read_log(EntityType::Identity, UNASSIGNED, ordered([record]))
        .unwrap_err();
    assert!(matches!(error, LogError::ReservedEntity));
    assert_eq!(
        error.to_string(),
        "The reserved `UNASSIGNED` identity can't have a history"
    );
}

#[test]
fn a_stored_author_cannot_be_unassigned() {
    let task = task();
    let payload = encode_set_field(
        "title".parse().unwrap(),
        Value::String("Other title".into()),
    )
    .unwrap();
    let edit = Operation::new(
        EntityType::Task,
        OpKind::SetField,
        Subject::Change(task.entity()),
        Origin::Command {
            nonce: Nonce::generate().unwrap(),
            author: Author::Identity(UNASSIGNED),
        },
        OperationData {
            lamport: 2_u64.try_into().unwrap(),
            resolves: Default::default(),
            ts: 1_u64.try_into().unwrap(),
            payload,
        },
    )
    .unwrap()
    .encode()
    .unwrap();

    let id = edit.id();
    assert!(
        matches!(Schema::format_1().read_log(EntityType::Task, task.entity(), ordered([task, edit])), Err(LogError::ReservedAuthor { operation }) if operation == id)
    );
}

#[test]
fn a_stored_reporter_cannot_be_unassigned() {
    let schema = Schema::format_1();
    let initial = task_create(&format!(
        r#"{{"assignee":"{UNASSIGNED}","title":"A task","priority":"HIGH","reporter":"{UNASSIGNED}","status":"NOT STARTED"}}"#
    ));
    assert!(
        matches!(schema.read_log(EntityType::Task, initial.entity(), ordered([initial])), Err(LogError::InvalidOperation { source: FieldError::WrongForm { field, .. }, .. }) if field.as_str() == "reporter")
    );

    let task = task();
    let payload = encode_set_field(
        "reporter".parse().unwrap(),
        Value::String(UNASSIGNED.to_string()),
    )
    .unwrap();
    let changed = change(&task, OpKind::SetField, payload);
    assert!(
        matches!(schema.read_log(EntityType::Task, task.entity(), ordered([task, changed])), Err(LogError::InvalidOperation { source: FieldError::WrongForm { field, .. }, .. }) if field.as_str() == "reporter")
    );
}

#[test]
fn unassigned_cannot_name_a_project_parent_or_peer() {
    let schema = Schema::format_1();
    let task = task();
    let trail_payload::Payload::Create(create) = trail_payload::decode(task.operation()).unwrap()
    else {
        panic!("expected a create");
    };
    for (project, parent, expected) in [
        (UNASSIGNED, None, EntityType::Project),
        (id(1), Some(UNASSIGNED), EntityType::Task),
    ] {
        let record = operation(
            EntityType::Task,
            Subject::Create,
            OpKind::Create,
            1,
            encode_create(Create {
                fields: create.fields.clone(),
                body: String::new(),
                placement: Some(Placement {
                    kind: "TASK".into(),
                    project,
                    parent,
                }),
            })
            .unwrap(),
        );
        assert!(matches!(
            schema.read_log(EntityType::Task, record.entity(), ordered([record])),
            Err(LogError::ReservedReference { kind, .. }) if kind == expected
        ));
    }
    for kind in [OpKind::AddRelation, OpKind::RemoveRelation] {
        let payload = encode_relation(Relation {
            relation: "related".parse().unwrap(),
            peer: UNASSIGNED,
        })
        .unwrap();
        let edit = change(&task, kind, payload);
        assert!(matches!(
            schema.read_log(
                EntityType::Task,
                task.entity(),
                ordered([task.clone(), edit])
            ),
            Err(LogError::ReservedReference {
                kind: EntityType::Task,
                ..
            })
        ));
    }
}

#[test]
fn reference_checks_keep_an_assignee_that_a_later_edit_replaced() {
    let schema = Schema::format_1();
    let task = task();
    let entity = task.entity();
    let missing = id(2);
    let assignee = |id: EntityId| {
        encode_set_field("assignee".parse().unwrap(), Value::String(id.to_string())).unwrap()
    };
    let old = change(&task, OpKind::SetField, assignee(missing));
    let current = operation(
        EntityType::Task,
        Subject::Change(entity),
        OpKind::SetField,
        3,
        assignee(UNASSIGNED),
    );
    let operation = old.id();
    let log = schema
        .read_log(EntityType::Task, entity, ordered([task, old, current]))
        .unwrap();
    let contains = |kind, target| {
        matches!(kind, EntityType::Identity) && target == id(0)
            || matches!(kind, EntityType::Project) && target == id(1)
    };

    assert!(matches!(
        log.check_references(contains),
        Err(LogError::MissingReference { operation: source, kind: EntityType::Identity, target })
            if source == operation && target == missing
    ));
}

#[test]
fn a_checked_task_carries_its_typed_placement_and_updated_fields() {
    let schema = Schema::format_1();
    let first = task();
    let entity = first.entity();
    let edit = change(
        &first,
        OpKind::SetField,
        encode_set_field(
            trail_schema::fields::STATUS,
            Value::String("COMPLETE".into()),
        )
        .unwrap(),
    );
    let contains = |kind, target| {
        matches!(kind, EntityType::Identity) && target == id(0)
            || matches!(kind, EntityType::Project) && target == id(1)
    };
    let base = schema
        .read_task_log(entity, ordered([first]))
        .unwrap()
        .check_references(contains)
        .unwrap();
    let history = schema
        .append_log(&base, ordered([edit]))
        .unwrap()
        .check_references(|kind, target| kind == EntityType::Identity && target == id(0))
        .unwrap();
    let proof = history.typed();
    let task = proof.fields();

    assert_eq!(task.placement.kind.as_str(), "TASK");
    assert_eq!(task.placement.project, id(1));
    assert_eq!(task.fields.title.as_str(), "A task");
    assert_eq!(task.fields.status.as_str(), "COMPLETE");
    assert_eq!(task.fields.assignee, UNASSIGNED);
    assert_eq!(task.fields.reporter, id(0));
}

#[test]
fn checked_history_keeps_identities_at_each_setter_including_unassigned() {
    use trail_schema::fields::{ASSIGNEE, REPORTER, TITLE};

    let task = task();
    let initial = task.id();
    let assigned = id(2);
    let edit = change(
        &task,
        OpKind::SetField,
        encode_set_field(ASSIGNEE, Value::String(assigned.to_string())).unwrap(),
    );
    let changed = edit.id();
    let history = Schema::format_1()
        .read_log(EntityType::Task, task.entity(), ordered([task, edit]))
        .unwrap()
        .check_references(|kind, target| {
            (kind == EntityType::Identity && (target == assigned || target == id(0)))
                || (kind == EntityType::Project && target == id(1))
        })
        .unwrap();

    assert_eq!(history.identity_value(initial, &ASSIGNEE), Some(UNASSIGNED));
    assert_eq!(history.identity_value(initial, &REPORTER), Some(id(0)));
    assert_eq!(history.identity_value(changed, &ASSIGNEE), Some(assigned));
    assert_eq!(history.identity_value(changed, &REPORTER), None);
    assert_eq!(history.identity_value(initial, &TITLE), None);
}

#[test]
fn missing_placement_is_reported_before_missing_field_identities_of_the_same_change() {
    let schema = Schema::format_1();
    let assignee = id(2);
    let reporter = id(3);
    let task = task_create(&format!(
        r#"{{"assignee":"{assignee}","reporter":"{reporter}","title":"A task","priority":"HIGH","status":"NOT STARTED"}}"#
    ));
    let operation = task.id();
    let log = schema
        .read_log(EntityType::Task, task.entity(), ordered([task]))
        .unwrap();

    assert!(matches!(
        log.check_references(|kind, target| kind == EntityType::Identity && target == id(0)),
        Err(LogError::MissingReference { operation: source, kind: EntityType::Project, target })
            if source == operation && target == id(1)
    ));
}

#[test]
fn membership_checks_authors_placement_identity_values_and_added_peers_in_order() {
    let task = task();
    let entity = task.entity();
    let assignee = id(2);
    let peer = id(3);
    let assign = change(
        &task,
        OpKind::SetField,
        encode_set_field(
            "assignee".parse().unwrap(),
            Value::String(assignee.to_string()),
        )
        .unwrap(),
    );
    let peer_op = |kind, peer, time| {
        operation(
            EntityType::Task,
            Subject::Change(entity),
            kind,
            time,
            encode_relation(Relation {
                relation: "related".parse().unwrap(),
                peer,
            })
            .unwrap(),
        )
    };
    let add = peer_op(OpKind::AddRelation, peer, 3);
    let remove = peer_op(OpKind::RemoveRelation, id(4), 4);
    let log = Schema::format_1()
        .read_log(
            EntityType::Task,
            entity,
            ordered([remove, task, add, assign]),
        )
        .unwrap();
    let mut seen = Vec::new();

    log.check_references(|kind, target| {
        seen.push((kind, target));
        true
    })
    .unwrap();

    use EntityType::{Identity, Project, Task};
    assert_eq!(
        seen,
        [
            (Identity, id(0)),
            (Project, id(1)),
            (Identity, id(0)),
            (Identity, id(0)),
            (Identity, assignee),
            (Identity, id(0)),
            (Task, peer),
            (Identity, id(0)),
        ]
    );
}

#[test]
fn stored_string_sets_use_the_order_of_their_json_spellings() {
    let json = |strings: &[&str]| {
        Value::Array(
            strings
                .iter()
                .map(|text| Value::String((*text).into()))
                .collect(),
        )
    };
    let in_order = json(&[" ", "\n"]);
    let reversed = json(&["\n", " "]);
    let repeated = json(&["a", "a"]);

    assert_eq!(
        trail_schema::fields::stored_strings(&in_order),
        Some(vec![" ", "\n"])
    );
    assert_eq!(trail_schema::fields::stored_strings(&reversed), None);
    assert_eq!(trail_schema::fields::stored_strings(&repeated), None);
}

#[test]
fn a_stored_task_create_needs_an_assignee() {
    let reporter = id(0);
    let task = task_create(&format!(
        r#"{{"title":"A task","priority":"HIGH","reporter":"{reporter}","status":"NOT STARTED"}}"#
    ));
    assert!(
        matches!(Schema::format_1().read_log(EntityType::Task, task.entity(), ordered([task])),
        Err(LogError::InvalidOperation { source: FieldError::Missing(field), .. }) if field.as_str() == "assignee")
    );
}

#[test]
fn creates_require_each_field_designated_for_the_entity_type() {
    let schema = Schema::format_1();
    let reporter = id(0);
    let cases = [
        (
            EntityType::Task,
            task_create(&format!(
                r#"{{"assignee":"{UNASSIGNED}","priority":"HIGH","reporter":"{reporter}","status":"NOT STARTED"}}"#
            )),
            "title",
        ),
        (
            EntityType::Task,
            task_create(&format!(
                r#"{{"assignee":"{UNASSIGNED}","title":"A task","reporter":"{reporter}","status":"NOT STARTED"}}"#
            )),
            "priority",
        ),
        (
            EntityType::Task,
            task_create(&format!(
                r#"{{"assignee":"{UNASSIGNED}","title":"A task","priority":"HIGH","status":"NOT STARTED"}}"#
            )),
            "reporter",
        ),
        (
            EntityType::Task,
            task_create(&format!(
                r#"{{"assignee":"{UNASSIGNED}","title":"A task","priority":"HIGH","reporter":"{reporter}"}}"#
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
                schema.read_log(ty, operation.into(), ordered([record])),
                Err(LogError::InvalidOperation { operation: failed, source: FieldError::Missing(ref name) })
                    if failed == operation && name.as_str() == field
            ),
            "{ty:?}: {field}"
        );
    }
}

#[test]
fn a_task_can_store_more_than_one_legacy_key() {
    let initial = task();
    let payload = encode_set_field(
        "legacy_keys".parse().unwrap(),
        Value::Array(vec![
            Value::String("TRAIL-12".to_owned()),
            Value::String("TRAIL-nxad".to_owned()),
        ]),
    )
    .unwrap();
    let edit = change(&initial, OpKind::SetField, payload);

    Schema::format_1()
        .read_log(EntityType::Task, initial.entity(), ordered([initial, edit]))
        .unwrap();
}

#[test]
fn a_stored_string_set_is_in_canonical_byte_order() {
    let schema = Schema::format_1();
    let unsorted = create(
        EntityType::Identity,
        r#"{"name":"Agent","aliases":["\n","A"]}"#,
    );
    let error = schema
        .read_log(EntityType::Identity, unsorted.entity(), ordered([unsorted]))
        .unwrap_err();
    assert!(
        matches!(error, LogError::InvalidOperation { source: FieldError::WrongForm { field, .. }, .. } if field.as_str() == "aliases")
    );

    let sorted = create(
        EntityType::Identity,
        r#"{"name":"Agent","aliases":["A","\n"]}"#,
    );
    schema
        .read_log(EntityType::Identity, sorted.entity(), ordered([sorted]))
        .unwrap();
}

#[test]
fn an_empty_set_field_is_corruption() {
    let schema = Schema::format_1();
    let identity = create(EntityType::Identity, r#"{"name":"Agent","aliases":[]}"#);
    let task = task();
    let edit = change(
        &task,
        OpKind::SetField,
        encode_set_field("legacy_keys".parse().unwrap(), Value::Array(vec![])).unwrap(),
    );
    for (initial, edits, field) in [
        (identity, vec![], "aliases"),
        (task, vec![edit], "legacy_keys"),
    ] {
        let ty = initial.entity_type();
        let entity = initial.entity();
        let result = schema.read_log(ty, entity, ordered(std::iter::once(initial).chain(edits)));
        assert!(
            matches!(result, Err(LogError::InvalidOperation { source: FieldError::WrongForm { field: failed, .. }, .. }) if failed.as_str() == field)
        );
    }
}

#[test]
fn supported_fields_reject_stored_values_of_the_wrong_form() {
    let schema = Schema::format_1();
    let reporter = id(0);
    let task = task_create(&format!(
        r#"{{"assignee":"{UNASSIGNED}","title":"A task","priority":"HIGH","reporter":"{reporter}","status":"NOT STARTED"}}"#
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
        (&task, "legacy_keys", r#""TRAIL-12""#),
        (&task, "legacy_keys", r#"["TRAIL-12",17]"#),
        (&task, "legacy_keys", r#"["TRAIL-12","TRAIL-12"]"#),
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
            ordered([initial.clone(), change]),
        );
        assert!(
            matches!(result, Err(LogError::InvalidOperation { operation: failed, source: FieldError::WrongForm { field: name, .. } }) if failed == operation && name.as_str() == field),
            "{field}: {value} was not rejected"
        );
    }
    let create = task_create(&format!(
        r#"{{"assignee":"{UNASSIGNED}","title":false,"priority":"HIGH","reporter":"{reporter}","status":"NOT STARTED"}}"#
    ));
    assert!(matches!(
        schema.read_log(EntityType::Task, create.entity(), ordered([create])),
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
        (&task, "assignee"),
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
            matches!(schema.read_log(initial.entity_type(), initial.entity(), ordered([initial.clone(), unset])),
                Err(LogError::InvalidOperation { operation, .. }) if operation == id),
            "{field} is required"
        );
    }
}

#[test]
fn an_unset_must_name_a_field_of_its_entity_type() {
    let schema = Schema::format_1();
    let task = task();
    for field in ["unknown", "email"] {
        let field = field.parse().unwrap();
        let unset = change(
            &task,
            OpKind::UnsetField,
            encode_unset_field(&field).unwrap(),
        );
        assert_rejected(&schema, &task, unset, FieldError::Unknown(field));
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
fn resolve_checks_each_target() {
    let schema = Schema::format_1();
    let task = task();
    let entity = task.entity();
    let email = "email".parse().unwrap();
    let unknown_relation = Relation {
        relation: "follows".parse().unwrap(),
        peer: id(2),
    };
    let bad_relation = FieldError::UnknownRelation(unknown_relation.relation.clone());
    for (part, expected) in [
        (
            Part::Field(email),
            FieldError::Unknown("email".parse().unwrap()),
        ),
        (Part::Relation(unknown_relation), bad_relation),
    ] {
        let payload = encode_resolve(&Resolve {
            parents: vec![],
            targets: vec![Target { entity, part }],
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
        matches!(schema.read_log(EntityType::Task, entity, ordered([task, conflict].into_iter().chain(sides))),
        Err(LogError::InvalidOperation { operation: failed, source: FieldError::Unknown(field) })
            if failed == operation && field.as_str() == "email")
    );
}

#[test]
fn stored_vocabularies_require_exact_members_not_normalized_user_spellings() {
    let schema = Schema::format_1();
    let reporter = id(0);
    let task = task_create(&format!(
        r#"{{"assignee":"{UNASSIGNED}","title":"A task","priority":"HIGH","reporter":"{reporter}","status":"NOT STARTED"}}"#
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
            ("assignee", UNASSIGNED.to_string()),
            ("priority", "HIGH".into()),
        ]
        .into_iter()
        .map(|(name, text)| (name.parse().unwrap(), Value::String(text)))
        .collect(),
        "task",
    );
    assert!(matches!(
        schema.read_log(EntityType::Task, invalid_kind.entity(), ordered([invalid_kind])),
        Err(LogError::InvalidOperation { source: FieldError::UnknownKind(kind), .. }) if kind == "task"
    ));
}

fn assert_rejected(schema: &Schema, initial: &Record, changed: Record, error: FieldError) {
    let changed_id = changed.id();
    let got = schema.read_log(
        initial.entity_type(),
        initial.entity(),
        ordered([initial.clone(), changed]),
    );
    let Err(LogError::InvalidOperation { operation, source }) = got else {
        panic!("expected invalid operation {changed_id}: {error}");
    };
    assert_eq!(operation, changed_id);
    assert_eq!(source, error);
}

#[test]
fn an_append_checks_its_references_without_rechecking_the_pinned_history() {
    let schema = Schema::format_1();
    let create = task();
    let before = schema
        .read_task_log(create.entity(), ordered([create.clone()]))
        .unwrap()
        .check_references(|_, _| true)
        .unwrap();
    let assignee = id(9);
    let change = change(
        &create,
        OpKind::SetField,
        encode_set_field(
            "assignee".parse().unwrap(),
            Value::String(assignee.to_string()),
        )
        .unwrap(),
    );
    let mut observed = Vec::new();

    let history = schema
        .append_log(&before, ordered([change.clone()]))
        .unwrap()
        .check_references(|kind, target| {
            observed.push((kind, target));
            true
        })
        .unwrap();

    assert_eq!(
        observed,
        [
            (EntityType::Identity, id(0)),
            (EntityType::Identity, assignee)
        ]
    );
    assert_eq!(
        history.identity_value(create.id(), &trail_schema::fields::REPORTER),
        Some(id(0))
    );
    assert_eq!(
        history.identity_value(change.id(), &trail_schema::fields::ASSIGNEE),
        Some(assignee)
    );
    let full = schema
        .read_log(EntityType::Task, create.entity(), ordered([create, change]))
        .unwrap()
        .check_references(|_, _| true)
        .unwrap();
    assert_eq!(history.log(), full.log());
}
