use trail_jcs::Value;
use trail_log::Log;
use trail_op::{EntityType, Record};
use trail_projection::project;

use crate::support::id;

fn nonce() -> String {
    trail_nonce::Nonce::generate().unwrap().to_string()
}

fn record(text: String) -> Record {
    Record::parse(text.as_bytes()).expect("a stored record is canonical")
}

/// Records written as storage spec appendix A.1 and A.2 show them: canonical
/// bytes of a create, a field change, a merge-made conflict, and a
/// `manual_edit` that resolves it.
#[test]
fn a_log_of_stored_records_projects_to_the_state_the_last_operation_leaves() {
    let (author, project_id) = (id(1), id(2));
    let create = record(format!(
        r#"{{"author":"{author}","lamport":1,"nonce":"{}","op":"create","payload":{{"fields":{{"assignee":"{author}","priority":"MEDIUM","reporter":"{author}","status":"NOT STARTED","title":"Import progress indicator"}},"placement":{{"kind":"TASK","project":"{project_id}"}}}},"source":"command","ts":1795824000000,"type":"task","v":1}}"#,
        nonce()
    ));
    let entity = create.id();
    let started = record(format!(
        r#"{{"author":"{author}","entity":"{entity}","lamport":2,"nonce":"{}","op":"set_field","payload":{{"field":"status","value":"IN PROGRESS"}},"source":"command","ts":1795824100000,"type":"task","v":1}}"#,
        nonce()
    ));
    let other = record(format!(
        r#"{{"author":"{author}","entity":"{entity}","lamport":2,"nonce":"{}","op":"set_field","payload":{{"field":"status","value":"REVIEW"}},"source":"command","ts":1795824100000,"type":"task","v":1}}"#,
        nonce()
    ));
    let mut parents = [other.id().to_string(), started.id().to_string()];
    parents.sort();
    let conflict = record(format!(
        r#"{{"entity":"{entity}","lamport":3,"op":"conflict","payload":{{"kind":"concurrent","metadata":{{"base":"{entity}"}},"parents":["{}","{}"],"targets":[{{"entity":"{entity}","part":"field:status"}}]}},"source":"merge","ts":1795900000000,"type":"task","v":1}}"#,
        parents[0], parents[1]
    ));
    let resolution = record(format!(
        r#"{{"author":"{author}","entity":"{entity}","lamport":4,"nonce":"{}","op":"set_field","payload":{{"field":"status","value":"COMPLETE"}},"resolves":["{}"],"source":"manual_edit","ts":1795910400000,"type":"task","v":1}}"#,
        nonce(),
        conflict.id()
    ));

    let open = Log::new(
        EntityType::Task,
        [
            create.clone(),
            started.clone(),
            other.clone(),
            conflict.clone(),
        ],
    )
    .unwrap();
    assert_eq!(project(&open).open_conflicts.len(), 1);

    let log = Log::new(
        EntityType::Task,
        [resolution, conflict, started, other, create],
    )
    .unwrap();
    let projection = project(&log);
    assert_eq!(
        projection.fields.get(&"status".parse().unwrap()),
        Some(&Value::String("COMPLETE".to_owned()))
    );
    assert!(projection.open_conflicts.is_empty());
    assert_eq!(
        projection.created_at.map(|time| time.millis()),
        Some(1795824000000)
    );
    assert_eq!(
        projection.updated_at.map(|time| time.millis()),
        Some(1795910400000)
    );
}
