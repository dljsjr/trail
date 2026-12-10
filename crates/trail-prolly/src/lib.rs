//! Canonical storage of a log: the same records give the same chunks and the
//! same tree, in whatever order they arrived.

mod append;
mod chunk;
mod index;

pub use append::{Append, ChunkWrite, Tail, append};

pub use chunk::{ChunkName, NameError};
use trail_id::OpId;
use trail_op::{OrderedRecords, Record, RecordOrderError};
use trail_recovery::{Recover, Recovery};

/// A log tree entry. A Git reader must map only `100644` blobs to chunks and
/// `040000` trees to index nodes.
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
    #[error(transparent)]
    NewerOperation(#[from] trail_op::NewerData),
    #[error("The history is empty")]
    EmptyLog,
    #[error("An append needs at least one change")]
    EmptyAppend,
    #[error("The history parts aren't arranged the way Trail writes them")]
    NonCanonical,
    #[error("The history's index isn't valid")]
    InvalidSpine,
    #[error("Change {0} doesn't come after the change before it")]
    OutOfOrder(OpId),
    #[error("More than one history part is named {0}")]
    NameCollision(ChunkName),
    #[error("History part {0} doesn't end with a newline")]
    MissingLineFeed(ChunkName),
    #[error("Couldn't read line {line} of history part {chunk}")]
    Record {
        chunk: ChunkName,
        line: usize,
        #[source]
        source: trail_op::Error,
    },
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::NewerOperation(_) => Some(Recovery::UpdateTrail),
            Self::EmptyAppend => Some(Recovery::Bug),
            Self::EmptyLog
            | Self::NonCanonical
            | Self::InvalidSpine
            | Self::OutOfOrder(_)
            | Self::NameCollision(_)
            | Self::MissingLineFeed(_)
            | Self::Record { .. } => None,
        }
    }
}

#[derive(Debug)]
pub struct Log {
    entries: Vec<Entry>,
    records: Vec<Record>,
}

impl Log {
    /// Builds the canonical arrangement of a record set. The caller checks
    /// that the records form a valid entity log.
    pub fn build(mut records: Vec<Record>) -> Result<Self, Error> {
        if records.is_empty() {
            return Err(Error::EmptyLog);
        }
        records.sort_unstable_by_key(Record::log_order);
        records.dedup_by_key(|record| record.log_order());
        let entries = index::arrange(chunks(records.iter()))?;
        Ok(Self { entries, records })
    }

    /// Reads a tree in entry order and rejects any non-canonical arrangement.
    pub fn read(entries: &[Entry]) -> Result<OrderedRecords, Error> {
        let mut records = Vec::new();
        let mut pending: Vec<_> = entries.iter().rev().collect();
        while let Some(entry) = pending.pop() {
            match entry {
                Entry::Index { entries, .. } => pending.extend(entries.iter().rev()),
                Entry::Chunk { name, bytes } => records.extend(read_chunk(name, bytes)?),
            }
        }
        let records = order_for_read(records)?;
        if Self::canonical_entries(&records)? != entries {
            return Err(Error::NonCanonical);
        }
        Ok(records)
    }

    /// Reconstructs storage entries from records already in log order.
    pub fn canonical_entries(records: &OrderedRecords) -> Result<Vec<Entry>, Error> {
        index::arrange(chunks(records.iter()))
    }

    /// IDs in each checked chunk, without copying its bytes.
    pub fn chunk_members(
        records: &OrderedRecords,
    ) -> impl Iterator<Item = (ChunkName, Vec<OpId>)> + '_ {
        let mut records = records.iter().peekable();
        std::iter::from_fn(move || {
            let name = name_of(records.peek()?);
            let mut ids = Vec::new();
            consume_chunk(0, &mut records, |record| ids.push(record.id()));
            Some((name, ids))
        })
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn into_entries(self) -> Vec<Entry> {
        self.entries
    }

    pub fn records(&self) -> &[Record] {
        &self.records
    }
}

pub(crate) fn read_checked_chunk(name: &ChunkName, bytes: &[u8]) -> Result<OrderedRecords, Error> {
    let records = order_for_read(read_chunk(name, bytes)?)?;
    let canonical = Log::canonical_entries(&records)?;
    if !matches!(canonical.as_slice(), [Entry::Chunk { name: arranged, bytes: contents }]
        if arranged == name && contents.as_slice() == bytes)
    {
        return Err(Error::NonCanonical);
    }
    Ok(records)
}

fn order_for_read(records: Vec<Record>) -> Result<OrderedRecords, Error> {
    OrderedRecords::new(records).map_err(|error| match error {
        RecordOrderError::Empty => Error::EmptyLog,
        RecordOrderError::Duplicate(_) => Error::NonCanonical,
    })
}

fn chunks<'a>(records: impl Iterator<Item = &'a Record>) -> Vec<Entry> {
    let mut chunks = Vec::new();
    let mut remaining = records.peekable();
    while let Some(first) = remaining.peek() {
        let name = name_of(first);
        let mut bytes = Vec::new();
        fill_chunk(&mut bytes, &mut remaining);
        chunks.push(Entry::Chunk { name, bytes });
    }
    chunks
}

fn check_distinct(previous: &ChunkName, next: &ChunkName) -> Result<(), Error> {
    if previous == next {
        return Err(Error::NameCollision(next.clone()));
    }
    Ok(())
}

fn name_of(record: &Record) -> ChunkName {
    ChunkName::new(record.lamport(), record.id())
}

/// The records of one chunk. Only [`Log::read`] checks the arrangement of a
/// whole log.
pub fn read_chunk(name: &ChunkName, bytes: &[u8]) -> Result<Vec<Record>, Error> {
    let lines = bytes
        .strip_suffix(b"\n")
        .ok_or_else(|| Error::MissingLineFeed(name.clone()))?;
    lines
        .split(|&byte| byte == b'\n')
        .enumerate()
        .map(|(i, line)| {
            Record::parse(line).map_err(|source| match source {
                trail_op::Error::NewerOperation(newer) => newer.into(),
                source => Error::Record {
                    chunk: name.clone(),
                    line: i + 1,
                    source,
                },
            })
        })
        .collect()
}

fn fill_chunk<'a>(bytes: &mut Vec<u8>, records: &mut impl Iterator<Item = &'a Record>) {
    consume_chunk(bytes.len(), records, |record| {
        bytes.extend_from_slice(record.as_bytes());
        bytes.push(b'\n');
    });
}

fn consume_chunk<'a>(
    mut bytes: usize,
    records: &mut impl Iterator<Item = &'a Record>,
    mut visit: impl FnMut(&'a Record),
) {
    for record in records {
        bytes += record.as_bytes().len() + 1;
        visit(record);
        if chunk::ends_after(record.id(), bytes) {
            break;
        }
    }
}
