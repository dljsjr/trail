use std::{path::Path, str::FromStr};

use trail_id::EntityId;
use trail_object_id::ObjectId;
use trail_op::EntityType;
use trail_recovery::{Recover, Recovery};
use trail_schema::Schema;
use trail_store::{Diff, Head, Joined, Locked, LogDelta, Store};

use crate::{
    EdgeKind, Projected, Row, RowData,
    codec::{self, Pack, Unpack},
    edges::Edges,
    files::{self, Digest, Root, Span, Stream, StreamName, Table},
    legacy::LegacyKeys,
};

#[derive(Debug, thiserror::Error)]
#[error("Couldn't read Trail's local cache")]
pub struct Doubt;

#[derive(Debug, thiserror::Error)]
#[error("Couldn't save Trail's local cache")]
pub struct Warning(#[source] trail_atomic_write::Error);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Store(#[from] trail_store::Error),
    #[error(transparent)]
    Projection(#[from] trail_entity::Error),
    #[error("Couldn't build Trail's local cache")]
    Build,
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::Store(error) => error.recovery(),
            Self::Projection(error) => error.recovery(),
            Self::Build => Some(Recovery::Bug),
        }
    }
}

#[derive(Clone, Copy)]
pub struct IdPrefix {
    lower: EntityId,
    upper: EntityId,
}

#[derive(Debug, thiserror::Error)]
#[error("must be a Trail ID prefix")]
pub struct InvalidIdPrefix;

impl FromStr for IdPrefix {
    type Err = InvalidIdPrefix;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text.is_empty() {
            return Err(InvalidIdPrefix);
        }
        // Padding a prefix on the right sets all unspecified ID bits to zero.
        let mut padded = [b'0'; 52];
        padded
            .get_mut(..text.len())
            .ok_or(InvalidIdPrefix)?
            .copy_from_slice(text.as_bytes());
        let lower: EntityId = std::str::from_utf8(&padded)
            .ok()
            .and_then(|text| text.parse().ok())
            .ok_or(InvalidIdPrefix)?;
        let mut upper = *lower.as_bytes();
        let bits = (text.len() * 5).min(256);
        for (index, byte) in upper.iter_mut().enumerate() {
            let specified = bits.saturating_sub(index * 8).min(8) as u32;
            *byte |= u8::MAX.checked_shr(specified).unwrap_or(0);
        }
        Ok(Self {
            lower,
            upper: EntityId::from_bytes(upper),
        })
    }
}

/// The store read through a held writer guard, including the guard used to join.
pub struct WriteAccess<'lock>(&'lock Store);

impl<'lock> From<&'lock Locked<'_>> for WriteAccess<'lock> {
    fn from(lock: &'lock Locked<'_>) -> Self {
        Self(lock.store())
    }
}

impl<'lock> From<&'lock Joined> for WriteAccess<'lock> {
    fn from(join: &'lock Joined) -> Self {
        Self(join.store())
    }
}

pub struct Cache<'schema> {
    schema: &'schema Schema,
    tree: ObjectId,
    ids: Vec<IdEntry>,
    edges: Edges,
    legacy: LegacyKeys,
    rows: Stream,
    bodies: Stream,
}

#[derive(Clone, Copy)]
struct IdEntry {
    id: EntityId,
    kind: EntityType,
    row: Span,
    body: Option<Span>,
}

impl IdEntry {
    const WIDTH: usize = 33 + 2 * Span::WIDTH;

    fn read(bytes: &[u8]) -> Option<Self> {
        let mut p = Unpack(bytes);
        let id = EntityId::from_bytes(p.fixed()?);
        let kind = codec::entity_kind(p.byte()?)?;
        let row = Span::read(&mut p)?;
        let body = match kind {
            EntityType::Identity if p.0 == [0; Span::WIDTH] => None,
            EntityType::Identity => return None,
            EntityType::Task | EntityType::Project => Some(Span::read(&mut p)?),
        };
        Some(Self {
            id,
            kind,
            row,
            body,
        })
    }

    fn write(self, p: &mut Pack) {
        p.fixed(self.id.as_bytes());
        p.byte(codec::kind_byte(self.kind));
        self.row.write(p);
        match self.body {
            Some(body) => body.write(p),
            None => p.fixed(&[0; Span::WIDTH]),
        }
    }
}

impl<'schema> Cache<'schema> {
    pub fn open(head: &Head<'_>, schema: &'schema Schema) -> Option<Self> {
        Self::open_at(&head.cache_dir(), head.tree(), schema)
    }

    fn open_at(dir: &Path, tree: ObjectId, schema: &'schema Schema) -> Option<Self> {
        let root = Root::read(dir)?;
        if root.tree != tree {
            return None;
        }
        let ids_bytes = root.table(dir, Table::Ids)?;
        let (chunks, []) = ids_bytes.as_chunks::<{ IdEntry::WIDTH }>() else {
            return None;
        };
        let ids: Vec<_> = chunks
            .iter()
            .map(|chunk| IdEntry::read(chunk))
            .collect::<Option<_>>()?;
        if !ids.windows(2).all(|pair| pair[0].id < pair[1].id)
            || !ids.iter().all(|entry| {
                entry.row.fits(root.rows) && entry.body.is_none_or(|body| body.fits(root.bodies))
            })
        {
            return None;
        }
        let edges = Edges::decode(schema, &root.table(dir, Table::Edges)?)?;
        let legacy = LegacyKeys::decode(&root.table(dir, Table::Legacy)?)?;
        let rows = Stream::open(dir, StreamName::Rows, root.generation, root.rows)?;
        let bodies = Stream::open(dir, StreamName::Bodies, root.generation, root.bodies)?;
        Some(Self {
            schema,
            tree,
            ids,
            edges,
            legacy,
            rows,
            bodies,
        })
    }

    /// Rebuilds from the pinned tree under the caller's writer lock. If saving
    /// fails, the checked rows can still answer queries for this command.
    pub fn rebuild<'lock>(
        lock: impl Into<WriteAccess<'lock>>,
        schema: &'schema Schema,
        warn: impl FnOnce(&Warning),
    ) -> Result<Self, Error> {
        let head = lock.into().0.head()?;
        let Diff::Changes(changes) = head.diff_since(None)? else {
            return Err(Error::Build);
        };
        let mut image = Image::default();
        for change in changes {
            let LogDelta::Upsert(log) = change else {
                return Err(Error::Build);
            };
            image.push(&Projected::read(schema, log.ty, log.location.read()?)?)?;
        }
        image.ids.sort_unstable_by_key(|entry| entry.id);
        image.edges.sort();
        image.legacy.sort();
        if let Err(error) = image.save(&head.cache_dir(), head.tree()) {
            warn(&Warning(error));
        }
        Ok(Self {
            schema,
            tree: head.tree(),
            ids: image.ids,
            edges: image.edges,
            legacy: image.legacy,
            rows: Stream::memory(image.rows),
            bodies: Stream::memory(image.bodies),
        })
    }

    pub fn tree(&self) -> ObjectId {
        self.tree
    }

    pub fn row(&self, id: EntityId) -> Result<Option<Row>, Doubt> {
        self.find(id)
            .map(|entry| {
                let bytes = self.rows.read(entry.row)?;
                self.decode_row(entry, &bytes)
            })
            .transpose()
    }

    pub fn body(&self, id: EntityId) -> Result<Option<String>, Doubt> {
        self.find(id)
            .and_then(|entry| entry.body)
            .map(|span| String::from_utf8(self.bodies.read(span)?.into_owned()).map_err(|_| Doubt))
            .transpose()
    }

    pub fn prefix(
        &self,
        kind: EntityType,
        prefix: IdPrefix,
    ) -> impl Iterator<Item = EntityId> + '_ {
        let start = self.ids.partition_point(|entry| entry.id < prefix.lower);
        let end = self.ids.partition_point(|entry| entry.id <= prefix.upper);
        self.ids
            .get(start..end)
            .into_iter()
            .flatten()
            .filter(move |entry| entry.kind == kind)
            .map(|entry| entry.id)
    }

    pub fn contains(&self, kind: EntityType, id: EntityId) -> bool {
        self.find(id).is_some_and(|entry| entry.kind == kind)
    }

    pub fn ids(&self, kind: EntityType) -> impl Iterator<Item = EntityId> + '_ {
        self.ids
            .iter()
            .filter(move |entry| entry.kind == kind)
            .map(|entry| entry.id)
    }

    pub fn legacy_key<'a>(
        &'a self,
        key: &'a str,
    ) -> impl Iterator<Item = Result<EntityId, Doubt>> + 'a {
        self.legacy.candidates(key).filter_map(move |id| {
            let row = self.row(id).and_then(|row| row.ok_or(Doubt));
            match row {
                Ok(Row {
                    data: RowData::Task(row),
                    ..
                }) => {
                    // The digest finds candidates. Only the complete key establishes a match.
                    row.legacy_keys?
                        .binary_search_by(|candidate| candidate.as_str().cmp(key))
                        .ok()
                        .map(|_| Ok(id))
                }
                _ => Some(Err(Doubt)),
            }
        })
    }

    pub fn edges_in<'a>(
        &'a self,
        target: EntityId,
        kind: EdgeKind<'_>,
    ) -> impl Iterator<Item = EntityId> + use<'a, 'schema> {
        self.edges.incoming(target, kind)
    }

    pub fn rows(&self) -> Result<impl Iterator<Item = Result<Row, Doubt>> + '_, Doubt> {
        let bytes = self.rows.read_all()?;
        Ok(self.ids.iter().map(move |entry| {
            let payload = entry.row.payload_at(&bytes).ok_or(Doubt)?;
            self.decode_row(entry, payload)
        }))
    }

    fn decode_row(&self, entry: &IdEntry, bytes: &[u8]) -> Result<Row, Doubt> {
        codec::decode(self.schema, bytes)
            .filter(|row| row.id == entry.id && row.kind() == entry.kind)
            .ok_or(Doubt)
    }

    fn find(&self, id: EntityId) -> Option<&IdEntry> {
        self.ids
            .binary_search_by_key(&id, |entry| entry.id)
            .ok()
            .and_then(|pos| self.ids.get(pos))
    }
}

#[derive(Default)]
struct Image {
    ids: Vec<IdEntry>,
    edges: Edges,
    legacy: LegacyKeys,
    rows: Vec<u8>,
    bodies: Vec<u8>,
}

impl Image {
    fn push(&mut self, projected: &Projected) -> Result<(), Error> {
        let row = projected.row();
        let bytes = codec::encode(row).ok_or(Error::Build)?;
        self.edges.add(row);
        self.legacy.add(row);
        self.ids.push(IdEntry {
            id: row.id,
            kind: row.kind(),
            row: files::push(&mut self.rows, &bytes),
            body: projected
                .body()
                .map(|body| files::push(&mut self.bodies, body.as_bytes())),
        });
        Ok(())
    }

    fn generation(&self) -> Digest {
        let mut hasher = blake3::Hasher::new();
        hasher.update(blake3::hash(&self.rows).as_bytes());
        hasher.update(blake3::hash(&self.bodies).as_bytes());
        *hasher.finalize().as_bytes()
    }

    fn save(&self, dir: &Path, tree: ObjectId) -> Result<(), trail_atomic_write::Error> {
        let generation = self.generation();
        files::replace(dir, StreamName::Rows, generation, &self.rows)?;
        files::replace(dir, StreamName::Bodies, generation, &self.bodies)?;
        let mut ids = Pack(Vec::with_capacity(IdEntry::WIDTH * self.ids.len()));
        for &entry in &self.ids {
            entry.write(&mut ids);
        }
        files::publish_root(
            dir,
            tree,
            generation,
            self.rows.len() as u64,
            self.bodies.len() as u64,
            [&ids.0, &self.edges.encode(), &self.legacy.encode()],
        )
    }
}

#[cfg(test)]
mod tests;
