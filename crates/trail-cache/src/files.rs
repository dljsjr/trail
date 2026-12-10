use std::{borrow::Cow, fs::File, os::unix::fs::FileExt, path::Path};

use trail_object_id::ObjectId;

use crate::{
    Doubt,
    codec::{Pack, Unpack},
};

const ROOT: &[u8] = b"trail-cache-root 1\n";
const COMPATIBILITY: &[u8] = b"4b1f3644-0a2d-4322-b701-e217d4cbe5c2\n";
const IDS: &[u8] = b"trail-cache-ids 1\n";

pub(crate) type Digest = [u8; blake3::OUT_LEN];

pub(crate) fn digest(bytes: &[u8]) -> Digest {
    *blake3::hash(bytes).as_bytes()
}

pub(crate) struct Root {
    pub(crate) tree: ObjectId,
    pub(crate) generation: Digest,
    pub(crate) rows: u64,
    pub(crate) bodies: u64,
    ids: Digest,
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
        let root = Self {
            tree: p.fixed()?.into(),
            generation: p.fixed()?,
            rows: p.number()?,
            bodies: p.number()?,
            ids: p.fixed()?,
        };
        p.0.is_empty().then_some(root)
    }

    pub(crate) fn read_ids(&self, dir: &Path) -> Option<Vec<u8>> {
        let bytes = std::fs::read(dir.join("ids")).ok()?;
        (bytes.starts_with(IDS) && digest(&bytes) == self.ids).then_some(bytes)
    }
}

pub(crate) fn publish_root(
    dir: &Path,
    tree: ObjectId,
    generation: Digest,
    rows: u64,
    bodies: u64,
    ids: &[u8],
) -> Result<(), trail_atomic_write::Error> {
    let mut table = Pack(IDS.to_vec());
    table.fixed(ids);
    trail_atomic_write::write(dir, "ids", &table.0)?;

    let mut p = Pack::default();
    p.fixed(&tree.into_bytes());
    p.fixed(&generation);
    p.number(rows);
    p.number(bodies);
    p.fixed(&digest(&table.0));
    let root = [ROOT, COMPATIBILITY, &digest(&p.0), &p.0].concat();
    trail_atomic_write::write(dir, "root", &root)
}

pub(crate) fn ids_payload(bytes: &[u8]) -> Option<&[u8]> {
    bytes.strip_prefix(IDS)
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
    hash: Digest,
}

impl Span {
    pub(crate) const WIDTH: usize = 16 + blake3::OUT_LEN;

    fn end(self) -> Option<u64> {
        self.offset
            .checked_add(self.length)?
            .checked_add(8 + blake3::OUT_LEN as u64)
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

    fn payload(self, bytes: &[u8]) -> Option<&[u8]> {
        let (length, bytes) = bytes.split_first_chunk::<8>()?;
        if u64::from_le_bytes(*length) != self.length {
            return None;
        }
        let (payload, hash) = bytes.split_at_checked(usize::try_from(self.length).ok()?)?;
        (hash == self.hash && digest(payload) == self.hash).then_some(payload)
    }
}

pub(crate) fn push(bytes: &mut Vec<u8>, payload: &[u8]) -> Span {
    let span = Span {
        offset: bytes.len() as u64,
        length: payload.len() as u64,
        hash: digest(payload),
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

    pub(crate) fn read(&self, span: Span) -> Result<Cow<'_, [u8]>, Doubt> {
        let end = span.end().filter(|end| *end <= self.length).ok_or(Doubt)?;
        match &self.data {
            Backing::Memory(bytes) => {
                let start = usize::try_from(span.offset).map_err(|_| Doubt)?;
                let end = usize::try_from(end).map_err(|_| Doubt)?;
                let bytes = bytes
                    .get(start..end)
                    .and_then(|record| span.payload(record))
                    .ok_or(Doubt)?;
                Ok(Cow::Borrowed(bytes))
            }
            Backing::Disk { file, header_len } => {
                let start = header_len.checked_add(span.offset).ok_or(Doubt)?;
                let mut bytes = vec![0; usize::try_from(end - span.offset).map_err(|_| Doubt)?];
                file.read_exact_at(&mut bytes, start).map_err(|_| Doubt)?;
                let payload = span.payload(&bytes).ok_or(Doubt)?;
                Ok(Cow::Owned(payload.to_vec()))
            }
        }
    }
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
