use trail_id::{EntityId, OpId};
use trail_jcs::{Value, parse};
use trail_log::Log;
use trail_op::{
    Author, CanonicalObject, EntityType, OpKind, Operation, OperationData, Origin, Record, Subject,
};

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
    Operation::new(
        EntityType::Task,
        kind,
        item.map_or(Subject::Create, Subject::Change),
        if merge {
            Origin::Merge
        } else {
            Origin::Command {
                nonce: "00000000000000000000000000".parse().unwrap(),
                author: Author::Identity(PROJECT.parse().unwrap()),
            }
        },
        OperationData {
            lamport: (lamport).try_into().unwrap(),
            resolves: resolves.into_iter().collect(),
            ts: 1_u64.try_into().unwrap(),
            payload: CanonicalObject::try_from(&payload).unwrap(),
        },
    )
    .unwrap()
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
    Log::new(EntityType::Task, records).unwrap()
}

pub fn target(item: EntityId, part: &str) -> String {
    format!(r#"{{"entity":"{item}","part":"{part}"}}"#)
}
