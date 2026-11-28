//! Canonical storage of a log (storage spec §8).

mod index;

pub use trail_chunking::ChunkName;
use trail_id::OpId;
use trail_op::Record;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Chunk {
        name: ChunkName,
        bytes: Vec<u8>,
    },
    Index {
        name: ChunkName,
        entries: Vec<Entry>,
    },
}

impl Entry {
    pub fn name(&self) -> &ChunkName {
        match self {
            Self::Chunk { name, .. } | Self::Index { name, .. } => name,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("log is empty")]
    EmptyLog,
    #[error("more than one chunk is named {0}")]
    NameCollision(ChunkName),
}

#[derive(Debug)]
pub struct Log {
    entries: Vec<Entry>,
    records: Vec<Record>,
}

impl Log {
    pub fn build(mut records: Vec<Record>) -> Result<Self, Error> {
        if records.is_empty() {
            return Err(Error::EmptyLog);
        }
        records.sort_unstable_by_key(order);
        records.dedup_by_key(|record| order(record));
        let entries = index::arrange(chunks(&records))?;
        Ok(Self { entries, records })
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn records(&self) -> &[Record] {
        &self.records
    }
}

fn order(record: &Record) -> (u64, OpId) {
    (record.lamport(), record.id())
}

fn chunks(records: &[Record]) -> Vec<Entry> {
    let mut chunks = Vec::new();
    let mut remaining = records.iter().peekable();
    while let Some(first) = remaining.peek() {
        let name = name_of(first);
        let mut bytes = Vec::new();
        for record in remaining.by_ref() {
            push_line(&mut bytes, record);
            if trail_chunking::ends_after(record.id(), bytes.len()) {
                break;
            }
        }
        chunks.push(Entry::Chunk { name, bytes });
    }
    chunks
}

fn name_of(record: &Record) -> ChunkName {
    ChunkName::new(record.lamport(), record.id())
}

fn push_line(bytes: &mut Vec<u8>, record: &Record) {
    bytes.extend_from_slice(record.as_bytes());
    bytes.push(b'\n');
}
