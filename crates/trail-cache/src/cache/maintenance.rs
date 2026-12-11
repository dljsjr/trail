use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    mem,
};

use trail_store::{Diff, LogDelta};

use super::*;

type Hints = BTreeMap<(EntityType, EntityId, ObjectId), Projected>;

impl<'schema> Cache<'schema> {
    /// Reuses a checked cache for the pinned tree, or brings it up to date.
    /// A supplied projection is used only for the exact log checked in Git.
    pub fn refresh<'store>(
        lock: &Locked<'store>,
        schema: &'schema Schema,
        hints: impl IntoIterator<Item = Projected>,
        warn: impl FnOnce(&Warning),
    ) -> Result<(Head<'store>, Self), Error> {
        let head = lock.head()?;
        let dir = head.cache_dir();
        let base = match Root::read(&dir).and_then(|root| Self::open_with_root(&dir, root, schema))
        {
            Some(cache) if cache.tree == head.tree() => return Ok((head, cache)),
            base => base,
        };
        let hints = hints
            .into_iter()
            .map(|hint| {
                let row = hint.row();
                ((row.kind(), row.id, row.log_tree), hint)
            })
            .collect();
        let cache = Self::maintain(&head, schema, base, hints, warn)?;
        Ok((head, cache))
    }

    /// Discards a doubtful cache, including one whose record failed to read.
    pub fn rebuild<'store>(
        lock: &Locked<'store>,
        schema: &'schema Schema,
        warn: impl FnOnce(&Warning),
    ) -> Result<(Head<'store>, Self), Error> {
        let head = lock.head()?;
        let cache = Self::maintain(&head, schema, None, Hints::new(), warn)?;
        Ok((head, cache))
    }

    fn maintain(
        head: &Head<'_>,
        schema: &'schema Schema,
        mut base: Option<Self>,
        hints: Hints,
        warn: impl FnOnce(&Warning),
    ) -> Result<Self, Error> {
        let dir = head.cache_dir();
        loop {
            let changes = match head.diff_since(base.as_ref().map(|cache| cache.tree))? {
                Diff::Changes(changes) => changes,
                Diff::UnavailableBase if base.is_some() => {
                    base = None;
                    continue;
                }
                Diff::UnavailableBase => return Err(Error::Build),
            };
            let mut image = Image::from_base(base.as_mut());
            image.apply(schema, changes, &hints)?;
            let (cache, warning) = match base.as_ref() {
                Some(previous) => match image.finish_delta(&dir, head.tree(), schema, previous) {
                    Ok(result) => result,
                    Err(Doubt) => {
                        base = None;
                        continue;
                    }
                },
                None => image.finish_whole(&dir, head.tree(), schema),
            };
            if let Some(warning) = warning {
                warn(&warning);
            }
            return Ok(cache);
        }
    }
}

#[derive(Default)]
struct Image {
    ids: Vec<IdEntry>,
    edges: Edges,
    legacy: LegacyKeys,
    rows: Vec<u8>,
    bodies: Vec<u8>,
    start_rows: u64,
    start_bodies: u64,
}

impl Image {
    fn from_base(base: Option<&mut Cache<'_>>) -> Self {
        base.map_or_else(Self::default, |base| Self {
            ids: mem::take(&mut base.ids),
            edges: mem::take(&mut base.edges),
            legacy: mem::take(&mut base.legacy),
            start_rows: base.rows.length,
            start_bodies: base.bodies.length,
            ..Self::default()
        })
    }

    fn apply(
        &mut self,
        schema: &Schema,
        changes: Vec<LogDelta<'_>>,
        hints: &Hints,
    ) -> Result<(), Error> {
        let changed: BTreeSet<_> = changes
            .iter()
            .map(|change| match change {
                LogDelta::Upsert(log) => log.entity(),
                LogDelta::Remove(_, id) => *id,
            })
            .collect();
        let keep = |id| !changed.contains(&id);
        self.ids.retain(|entry| keep(entry.id));
        self.edges.retain_sources(keep);
        self.legacy.retain_sources(keep);
        for change in changes {
            let LogDelta::Upsert(log) = change else {
                continue;
            };
            let key = (log.ty, log.entity(), log.location.object_id());
            if let Some(projected) = hints.get(&key) {
                self.push(projected)?;
            } else {
                self.push(&Projected::read(schema, log.ty, log.location.read()?)?)?;
            }
        }
        self.ids.sort_unstable_by_key(|entry| entry.id);
        self.edges.sort();
        self.legacy.sort();
        Ok(())
    }

    fn push(&mut self, projected: &Projected) -> Result<(), Error> {
        let row = projected.row();
        let bytes = codec::encode(row).ok_or(Error::Build)?;
        self.edges.add(row);
        self.legacy.add(row);
        self.ids.push(IdEntry {
            id: row.id,
            kind: row.kind(),
            row: append_record(&mut self.rows, self.start_rows, &bytes)?,
            body: projected
                .body()
                .map(|body| append_record(&mut self.bodies, self.start_bodies, body.as_bytes()))
                .transpose()?,
        });
        Ok(())
    }

    fn finish_delta<'schema>(
        mut self,
        dir: &Path,
        tree: ObjectId,
        schema: &'schema Schema,
        base: &Cache<'_>,
    ) -> Result<(Cache<'schema>, Option<Warning>), Doubt> {
        let rows = self
            .start_rows
            .checked_add(self.rows.len() as u64)
            .ok_or(Doubt)?;
        let bodies = self
            .start_bodies
            .checked_add(self.bodies.len() as u64)
            .ok_or(Doubt)?;
        if self.should_compact(rows, bodies) {
            self.copy_live(base)?;
            return Ok(self.finish_whole(dir, tree, schema));
        }
        let warning = match self.save_delta(dir, tree, base, rows, bodies) {
            Ok(()) => {
                if let (Some(rows), Some(bodies)) = (
                    Stream::open(dir, StreamName::Rows, base.generation, rows),
                    Stream::open(dir, StreamName::Bodies, base.generation, bodies),
                ) {
                    return Ok((
                        self.readable(schema, tree, base.generation, rows, bodies),
                        None,
                    ));
                }
                None
            }
            Err(error) => Some(error),
        };
        self.copy_live(base)?;
        Ok((self.in_memory(schema, tree, base.generation), warning))
    }

    fn finish_whole<'schema>(
        self,
        dir: &Path,
        tree: ObjectId,
        schema: &'schema Schema,
    ) -> (Cache<'schema>, Option<Warning>) {
        let generation = self.generation();
        let warning = self.save_whole(dir, tree, generation).err();
        (self.in_memory(schema, tree, generation), warning)
    }

    fn in_memory<'schema>(
        mut self,
        schema: &'schema Schema,
        tree: ObjectId,
        generation: Digest,
    ) -> Cache<'schema> {
        let rows = Stream::memory(mem::take(&mut self.rows));
        let bodies = Stream::memory(mem::take(&mut self.bodies));
        self.readable(schema, tree, generation, rows, bodies)
    }

    fn should_compact(&self, rows: u64, bodies: u64) -> bool {
        const MIN_DEAD_BYTES: u64 = 64 * 1024;
        let live = self
            .ids
            .iter()
            .flat_map(|entry| [Some(entry.row), entry.body])
            .flatten()
            .map(Span::record_len)
            .fold(0_u64, u64::saturating_add);
        let dead = rows.saturating_add(bodies).saturating_sub(live);
        dead > live && dead > MIN_DEAD_BYTES
    }

    fn copy_live(&mut self, base: &Cache<'_>) -> Result<(), Doubt> {
        let mut rows = Vec::new();
        let mut bodies = Vec::new();
        for entry in &mut self.ids {
            let row = read_record(&base.rows, &self.rows, entry.row)?;
            entry.row = files::push(&mut rows, &row);
            if let Some(span) = entry.body {
                let body = read_record(&base.bodies, &self.bodies, span)?;
                entry.body = Some(files::push(&mut bodies, &body));
            }
        }
        self.rows = rows;
        self.bodies = bodies;
        Ok(())
    }

    fn generation(&self) -> Digest {
        let mut hasher = blake3::Hasher::new();
        hasher.update(blake3::hash(&self.rows).as_bytes());
        hasher.update(blake3::hash(&self.bodies).as_bytes());
        *hasher.finalize().as_bytes()
    }

    fn save_whole(&self, dir: &Path, tree: ObjectId, generation: Digest) -> Result<(), Warning> {
        files::replace(dir, StreamName::Rows, generation, &self.rows).map_err(report)?;
        files::replace(dir, StreamName::Bodies, generation, &self.bodies).map_err(report)?;
        self.save_tables(
            dir,
            tree,
            generation,
            self.rows.len() as u64,
            self.bodies.len() as u64,
        )
    }

    fn save_delta(
        &self,
        dir: &Path,
        tree: ObjectId,
        base: &Cache<'_>,
        rows: u64,
        bodies: u64,
    ) -> Result<(), Warning> {
        files::append(dir, StreamName::Rows, base.rows.length, &self.rows).map_err(report)?;
        files::append(dir, StreamName::Bodies, base.bodies.length, &self.bodies).map_err(report)?;
        self.save_tables(dir, tree, base.generation, rows, bodies)
    }

    fn save_tables(
        &self,
        dir: &Path,
        tree: ObjectId,
        generation: Digest,
        rows: u64,
        bodies: u64,
    ) -> Result<(), Warning> {
        let mut ids = Pack(Vec::with_capacity(IdEntry::WIDTH * self.ids.len()));
        for &entry in &self.ids {
            entry.write(&mut ids);
        }
        files::publish_root(
            dir,
            tree,
            generation,
            rows,
            bodies,
            [&ids.0, &self.edges.encode(), &self.legacy.encode()],
        )
        .map_err(report)
    }

    fn readable<'schema>(
        self,
        schema: &'schema Schema,
        tree: ObjectId,
        generation: Digest,
        rows: Stream,
        bodies: Stream,
    ) -> Cache<'schema> {
        Cache {
            schema,
            tree,
            generation,
            ids: self.ids,
            edges: self.edges,
            legacy: self.legacy,
            rows,
            bodies,
        }
    }
}

fn append_record(bytes: &mut Vec<u8>, base: u64, payload: &[u8]) -> Result<Span, Error> {
    let mut span = files::push(bytes, payload);
    span.offset = span.offset.checked_add(base).ok_or(Error::Build)?;
    Ok(span)
}

fn read_record<'a>(
    base: &'a Stream,
    suffix: &'a [u8],
    mut span: Span,
) -> Result<Cow<'a, [u8]>, Doubt> {
    if let Some(offset) = span.offset.checked_sub(base.length) {
        span.offset = offset;
        span.payload_at(suffix).map(Cow::Borrowed).ok_or(Doubt)
    } else {
        base.read(span)
    }
}

fn report(error: impl std::error::Error + Send + Sync + 'static) -> Warning {
    Warning(Box::new(error))
}
