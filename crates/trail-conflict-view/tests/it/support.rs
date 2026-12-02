use trail_id::{EntityId, OpId};
use trail_jcs::{Value, parse};
use trail_log::Log;
use trail_op::{CanonicalObject, EntityType, OpKind, Operation, Record, Source};

pub const PROJECT: &str = "0123456789abcdefghjkmnpqrstvwxyz0123456789abcdefghjg";

pub fn record(
    item: Option<EntityId>,
    kind: OpKind,
    lamport: u64,
    payload: &str,
    resolves: Vec<OpId>,
) -> Record {
    let merge = matches!(kind, OpKind::Conflict | OpKind::Resolve);
    let Value::Object(payload) = parse(payload.as_bytes()).unwrap() else {
        panic!("operation payload must be a JSON object");
    };
    Operation {
        entity_type: EntityType::Task,
        kind,
        entity: item,
        lamport,
        resolves,
        nonce: (!merge).then(|| "00000000000000000000000000".parse().unwrap()),
        ts: 1,
        author: (!merge).then(|| PROJECT.parse().unwrap()),
        source: if merge {
            Source::Merge
        } else {
            Source::Command
        },
        meta: None,
        payload: CanonicalObject::try_from(&payload).unwrap(),
    }
    .encode()
    .unwrap()
}

pub fn create() -> Record {
    record(
        None,
        OpKind::Create,
        1,
        &format!(
            r#"{{"fields":{{"title":"Task"}},"placement":{{"kind":"TASK","parent":null,"project":"{PROJECT}"}}}}"#
        ),
        vec![],
    )
}

pub fn log(records: impl IntoIterator<Item = Record>) -> Log {
    Log::new(&"task".parse().unwrap(), records).unwrap()
}

pub fn target(item: EntityId, part: &str) -> String {
    format!(r#"{{"entity":"{item}","part":"{part}"}}"#)
}
