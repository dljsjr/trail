use trail_id::{EntityId, OpId};
use trail_jcs::{canonicalize, parse};
use trail_log::Log;
use trail_nonce::Nonce;
use trail_op::{CanonicalObject, EntityType, OpKind, Operation, Record, Source};
use trail_projection::{Projection, project};

/// A 52-symbol id that is the same for the same `n`.
pub fn id(n: u8) -> String {
    OpId::of(&[n]).to_string()
}

pub fn entity_id(n: u8) -> EntityId {
    id(n).parse().unwrap()
}

/// A valid operation of a task by an author, with a fresh nonce.
pub struct Op(Operation);

impl Op {
    pub fn new(kind: OpKind, lamport: u64, payload: &str) -> Self {
        let bytes = canonicalize(&parse(payload.as_bytes()).expect("a test payload is JSON"))
            .expect("a test payload is not too deep");
        Op(Operation {
            entity_type: EntityType::Task,
            kind,
            entity: None,
            lamport,
            resolves: Vec::new(),
            nonce: Some(Nonce::generate()),
            ts: 1_000 + lamport,
            author: Some(entity_id(1)),
            source: Source::Command,
            meta: None,
            payload: CanonicalObject::from_bytes(&bytes).expect("a test payload is an object"),
        })
    }

    pub fn ts(mut self, ts: u64) -> Self {
        self.0.ts = ts;
        self
    }

    pub fn resolving(mut self, conflicts: &[OpId]) -> Self {
        self.0.resolves = conflicts.to_vec();
        self
    }

    pub fn of(mut self, entity: EntityId) -> Self {
        self.0.entity = Some(entity);
        self
    }

    pub fn record(&self) -> Record {
        self.0.encode().expect("a test operation is valid")
    }
}

pub fn placement_json(kind: &str, parent: Option<u8>) -> String {
    let parent = parent.map_or("null".to_owned(), |n| format!(r#""{}""#, id(n)));
    format!(
        r#"{{"kind":"{kind}","parent":{parent},"project":"{}"}}"#,
        id(2)
    )
}

pub fn create_op(title: &str, body: Option<&str>) -> Op {
    let body = body.map_or(String::new(), |b| format!(r#","body":"{b}""#));
    Op::new(
        OpKind::Create,
        1,
        &format!(
            r#"{{"fields":{{"title":"{title}","status":"NOT STARTED"}}{body},"placement":{}}}"#,
            placement_json("TASK", None)
        ),
    )
}

/// A log under construction: the create, then operations of its entity.
pub struct Build {
    create: OpId,
    entity: EntityId,
    records: Vec<Record>,
}

impl Build {
    pub fn new(create: Op) -> Self {
        let create = create.record();
        Build {
            create: create.id(),
            entity: create.id().into(),
            records: vec![create],
        }
    }

    pub fn entity(&self) -> EntityId {
        self.entity
    }

    pub fn create_id(&self) -> OpId {
        self.create
    }

    /// Adds an operation of the log's entity and gives its id.
    pub fn add(&mut self, op: Op) -> OpId {
        let record = op.of(self.entity).record();
        let id = record.id();
        self.records.push(record);
        id
    }

    pub fn add_record(&mut self, record: Record) -> OpId {
        let id = record.id();
        self.records.push(record);
        id
    }

    pub fn project(&self) -> Projection {
        let task = "task".parse().unwrap();
        project(&Log::new(&task, self.records.clone()).expect("a test log is valid"))
    }
}
