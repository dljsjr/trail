use trail_id::EntityId;

use crate::{
    Row, RowData,
    codec::{Pack, Unpack},
    files::{Digest, digest},
};

#[derive(Default)]
pub(crate) struct LegacyKeys(Vec<(Digest, EntityId)>);

impl LegacyKeys {
    const WIDTH: usize = blake3::OUT_LEN + 32;

    pub(crate) fn add(&mut self, row: &Row) {
        if let RowData::Task(task) = &row.data {
            for key in task.legacy_keys.iter().flatten() {
                self.0.push((digest(key.as_bytes()), row.id));
            }
        }
    }

    pub(crate) fn retain_sources(&mut self, mut keep: impl FnMut(EntityId) -> bool) {
        self.0.retain(|&(_, id)| keep(id));
    }

    pub(crate) fn sort(&mut self) {
        self.0.sort_unstable();
        self.0.dedup();
    }

    pub(crate) fn candidates(&self, key: &str) -> impl Iterator<Item = EntityId> + '_ {
        let hash = digest(key.as_bytes());
        let start = self.0.partition_point(|entry| entry.0 < hash);
        let end = self.0.partition_point(|entry| entry.0 <= hash);
        self.0
            .get(start..end)
            .into_iter()
            .flatten()
            .map(|&(_, id)| id)
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut p = Pack(Vec::with_capacity(Self::WIDTH * self.0.len()));
        for (hash, id) in &self.0 {
            p.fixed(hash);
            p.entity(*id);
        }
        p.0
    }

    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        let (records, []) = bytes.as_chunks::<{ Self::WIDTH }>() else {
            return None;
        };
        let entries: Vec<_> = records
            .iter()
            .map(|bytes| {
                let mut p = Unpack(bytes);
                Some((p.fixed()?, p.entity()?))
            })
            .collect::<Option<_>>()?;
        entries
            .windows(2)
            .all(|pair| pair[0] < pair[1])
            .then_some(Self(entries))
    }
}
