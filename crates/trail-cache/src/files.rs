use std::{
    borrow::Cow,
    fs::{File, OpenOptions},
    os::unix::fs::FileExt,
    path::Path,
};

use trail_object_id::ObjectId;

use crate::{
    Doubt,
    codec::{Pack, Unpack},
};

const ROOT: &[u8] = b"trail-cache-root 1\n";
// An incompatible change to encoding, validation or projection needs a new ID.
const COMPATIBILITY: &[u8] = b"4b1f3644-0a2d-4322-b701-e217d4cbe5c2\n";
#[derive(Clone, Copy)]
pub(crate) enum Table {
    Ids,
    Edges,
    Legacy,
}

impl Table {
    const ALL: [Self; 3] = [Self::Ids, Self::Edges, Self::Legacy];

    fn filename(self) -> &'static str {
        match self {
            Self::Ids => "ids",
            Self::Edges => "edges",
            Self::Legacy => "legacy",
        }
    }

    fn magic(self) -> &'static [u8] {
        match self {
            Self::Ids => b"trail-cache-ids 1\n",
            Self::Edges => b"trail-cache-edges 1\n",
            Self::Legacy => b"trail-cache-legacy 1\n",
        }
    }
}

pub(crate) type Digest = [u8; blake3::OUT_LEN];

pub(crate) fn digest(bytes: &[u8]) -> Digest {
    *blake3::hash(bytes).as_bytes()
}

pub(crate) struct Root {
    pub(crate) tree: ObjectId,
    pub(crate) generation: Digest,
    pub(crate) rows: u64,
    pub(crate) bodies: u64,
    tables: [Digest; Table::ALL.len()],
}

impl Root {
    pub(crate) fn read(dir: &Path) -> Option<Self> {
        let bytes = std::fs::read(dir.join("root")).ok()?;
        let (expected, payload) = bytes
            .strip_prefix(ROOT)?
            .strip_prefix(COMPATIBILITY)?
            .split_first_chunk::<{ blake3::OUT_LEN }>()?;
        if &digest(payload) != expected {
            return None;
        }
        let mut p = Unpack(payload);
        let mut root = Self {
            tree: p.fixed()?.into(),
            generation: p.fixed()?,
            rows: p.number()?,
            bodies: p.number()?,
            tables: Default::default(),
        };
        for hash in &mut root.tables {
            *hash = p.fixed()?;
        }
        p.0.is_empty().then_some(root)
    }

    pub(crate) fn table(&self, dir: &Path, table: Table) -> Option<Vec<u8>> {
        let mut bytes = std::fs::read(dir.join(table.filename())).ok()?;
        let expected = self.tables.get(table as usize)?;
        if !bytes.starts_with(table.magic()) || digest(&bytes) != *expected {
            return None;
        }
        bytes.drain(..table.magic().len());
        Some(bytes)
    }
}

pub(crate) fn publish_root(
    dir: &Path,
    tree: ObjectId,
    generation: Digest,
    rows: u64,
    bodies: u64,
    tables: [&[u8]; Table::ALL.len()],
) -> Result<(), trail_atomic_write::Error> {
    let mut p = Pack::default();
    p.fixed(&tree.into_bytes());
    p.fixed(&generation);
    p.number(rows);
    p.number(bodies);
    for (table, bytes) in Table::ALL.into_iter().zip(tables) {
        let with_header = [table.magic(), bytes].concat();
        trail_atomic_write::write(dir, table.filename(), &with_header)?;
        p.fixed(&digest(&with_header));
    }
    let root = [ROOT, COMPATIBILITY, &digest(&p.0), &p.0].concat();
    trail_atomic_write::write(dir, "root", &root)
}

#[derive(Clone, Copy)]
pub(crate) enum StreamName {
    Rows,
    Bodies,
}

impl StreamName {
    fn filename(self) -> &'static str {
        match self {
            Self::Rows => "rows",
            Self::Bodies => "bodies",
        }
    }

    fn magic(self) -> &'static [u8] {
        match self {
            Self::Rows => b"trail-cache-rows 1\n",
            Self::Bodies => b"trail-cache-bodies 1\n",
        }
    }

    fn header_len(self) -> u64 {
        (self.magic().len() + blake3::OUT_LEN) as u64
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Span {
    pub(crate) offset: u64,
    pub(crate) length: u64,
    hash: [u8; Self::HASH_BYTES],
}

impl Span {
    const HASH_BYTES: usize = 16;
    pub(crate) const WIDTH: usize = 16 + Self::HASH_BYTES;
    const FRAME_BYTES: u64 = 8 + Self::HASH_BYTES as u64;

    pub(crate) fn record_len(self) -> u64 {
        self.length.saturating_add(Self::FRAME_BYTES)
    }

    fn hash(payload: &[u8]) -> [u8; Self::HASH_BYTES] {
        let mut short = [0; Self::HASH_BYTES];
        short.copy_from_slice(&blake3::hash(payload).as_bytes()[..Self::HASH_BYTES]);
        short
    }

    fn end(self) -> Option<u64> {
        self.offset
            .checked_add(self.length)?
            .checked_add(Self::FRAME_BYTES)
    }

    pub(crate) fn write(self, p: &mut Pack) {
        p.number(self.offset);
        p.number(self.length);
        p.fixed(&self.hash);
    }

    pub(crate) fn read(p: &mut Unpack<'_>) -> Option<Self> {
        Some(Self {
            offset: p.number()?,
            length: p.number()?,
            hash: p.fixed()?,
        })
    }

    pub(crate) fn fits(self, length: u64) -> bool {
        self.end().is_some_and(|end| end <= length)
    }

    pub(crate) fn payload_at(self, bytes: &[u8]) -> Option<&[u8]> {
        let start = usize::try_from(self.offset).ok()?;
        let end = usize::try_from(self.end()?).ok()?;
        self.payload(bytes.get(start..end)?)
    }

    fn payload(self, bytes: &[u8]) -> Option<&[u8]> {
        let (length, bytes) = bytes.split_first_chunk::<8>()?;
        if u64::from_le_bytes(*length) != self.length {
            return None;
        }
        let (payload, hash) = bytes.split_at_checked(usize::try_from(self.length).ok()?)?;
        (hash == self.hash && Self::hash(payload) == self.hash).then_some(payload)
    }
}

pub(crate) fn push(bytes: &mut Vec<u8>, payload: &[u8]) -> Span {
    let span = Span {
        offset: bytes.len() as u64,
        length: payload.len() as u64,
        hash: Span::hash(payload),
    };
    bytes.extend_from_slice(&span.length.to_le_bytes());
    bytes.extend_from_slice(payload);
    bytes.extend_from_slice(&span.hash);
    span
}

pub(crate) struct Stream {
    data: Backing,
    pub(crate) length: u64,
}

enum Backing {
    Memory(Vec<u8>),
    Disk { file: File, header_len: u64 },
}

impl Stream {
    pub(crate) fn memory(bytes: Vec<u8>) -> Self {
        Self {
            length: bytes.len() as u64,
            data: Backing::Memory(bytes),
        }
    }

    pub(crate) fn open(
        dir: &Path,
        name: StreamName,
        generation: Digest,
        length: u64,
    ) -> Option<Self> {
        let file = File::open(dir.join(name.filename())).ok()?;
        let header_len = name.header_len();
        if file.metadata().ok()?.len() < header_len.checked_add(length)? {
            return None;
        }
        let mut header = vec![0; usize::try_from(header_len).ok()?];
        file.read_exact_at(&mut header, 0).ok()?;
        if header.strip_prefix(name.magic())? != generation {
            return None;
        }
        Some(Self {
            data: Backing::Disk { file, header_len },
            length,
        })
    }

    pub(crate) fn read_all(&self) -> Result<Cow<'_, [u8]>, Doubt> {
        match &self.data {
            Backing::Memory(bytes) => Ok(Cow::Borrowed(bytes)),
            Backing::Disk { file, header_len } => {
                let mut bytes = vec![0; usize::try_from(self.length).map_err(|_| Doubt)?];
                file.read_exact_at(&mut bytes, *header_len)
                    .map_err(|_| Doubt)?;
                Ok(Cow::Owned(bytes))
            }
        }
    }

    pub(crate) fn read(&self, span: Span) -> Result<Cow<'_, [u8]>, Doubt> {
        let end = span.end().filter(|end| *end <= self.length).ok_or(Doubt)?;
        match &self.data {
            Backing::Memory(bytes) => {
                let bytes = span.payload_at(bytes).ok_or(Doubt)?;
                Ok(Cow::Borrowed(bytes))
            }
            Backing::Disk { file, header_len } => {
                let start = header_len.checked_add(span.offset).ok_or(Doubt)?;
                let mut bytes = vec![0; usize::try_from(end - span.offset).map_err(|_| Doubt)?];
                file.read_exact_at(&mut bytes, start).map_err(|_| Doubt)?;
                let length = span.payload(&bytes).ok_or(Doubt)?.len();
                bytes.copy_within(8..8 + length, 0);
                bytes.truncate(length);
                Ok(Cow::Owned(bytes))
            }
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("Couldn't append to {path}")]
pub(crate) struct AppendError {
    path: std::path::PathBuf,
    #[source]
    source: std::io::Error,
}

pub(crate) fn append(
    dir: &Path,
    name: StreamName,
    committed: u64,
    data: &[u8],
) -> Result<(), AppendError> {
    if data.is_empty() {
        return Ok(());
    }
    let path = dir.join(name.filename());
    let write = || {
        let offset = name
            .header_len()
            .checked_add(committed)
            .ok_or(std::io::ErrorKind::InvalidData)?;
        let file = OpenOptions::new().write(true).open(&path)?;
        file.write_all_at(data, offset)
    };
    write().map_err(|source| AppendError { path, source })
}

pub(crate) fn replace(
    dir: &Path,
    name: StreamName,
    generation: Digest,
    data: &[u8],
) -> Result<(), trail_atomic_write::Error> {
    let bytes = [name.magic(), &generation, data].concat();
    trail_atomic_write::write(dir, name.filename(), &bytes)
}
