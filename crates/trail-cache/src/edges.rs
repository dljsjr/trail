use std::collections::BTreeSet;

use trail_id::EntityId;
use trail_payload::RelationType;
use trail_schema::Schema;

use crate::{
    Row, RowData,
    codec::{Pack, Unpack},
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EdgeKind<'a> {
    Parent,
    Relation(&'a RelationType),
}

#[derive(Default)]
pub(crate) struct Edges(Vec<Edge>);

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Edge {
    target: EntityId,
    kind: Kind,
    source: EntityId,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Parent,
    Relation(RelationType),
}

impl Edge {
    const WIDTH: usize = 32 + 1 + 8 + 32;

    fn key(&self) -> (EntityId, EdgeKind<'_>) {
        let query = match &self.kind {
            Kind::Parent => EdgeKind::Parent,
            Kind::Relation(name) => EdgeKind::Relation(name),
        };
        (self.target, query)
    }
}

impl Edges {
    pub(crate) fn add(&mut self, row: &Row) {
        let RowData::Task(task) = &row.data else {
            return;
        };
        if let Some(target) = task.placement.parent {
            self.0.push(Edge {
                target,
                kind: Kind::Parent,
                source: row.id,
            });
        }
        self.0
            .extend(task.relations.iter().flat_map(|(relation, peers)| {
                peers.iter().map(|&target| Edge {
                    target,
                    kind: Kind::Relation(relation.clone()),
                    source: row.id,
                })
            }));
    }

    pub(crate) fn retain_sources(&mut self, mut keep: impl FnMut(EntityId) -> bool) {
        self.0.retain(|edge| keep(edge.source));
    }

    pub(crate) fn sort(&mut self) {
        self.0.sort_unstable();
    }

    pub(crate) fn incoming<'a>(
        &'a self,
        target: EntityId,
        kind: EdgeKind<'_>,
    ) -> impl Iterator<Item = EntityId> + use<'a> {
        let key = (target, kind);
        let start = self.0.partition_point(|edge| edge.key() < key);
        let end = self.0.partition_point(|edge| edge.key() <= key);
        self.0
            .get(start..end)
            .into_iter()
            .flatten()
            .map(|edge| edge.source)
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let names: Vec<_> = self
            .0
            .iter()
            .filter_map(|edge| match &edge.kind {
                Kind::Parent => None,
                Kind::Relation(name) => Some(name),
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let mut p = Pack::default();
        p.number(names.len() as u64);
        for name in &names {
            p.text(name.as_str());
        }
        for edge in &self.0 {
            p.entity(edge.target);
            match &edge.kind {
                Kind::Parent => {
                    p.byte(0);
                    p.number(0);
                }
                Kind::Relation(name) => {
                    p.byte(1);
                    p.number(names.partition_point(|candidate| *candidate < name) as u64);
                }
            }
            p.entity(edge.source);
        }
        p.0
    }

    pub(crate) fn decode(schema: &Schema, bytes: &[u8]) -> Option<Self> {
        let mut p = Unpack(bytes);
        let names = p.list(|p| {
            let name = p.text()?;
            schema
                .relation_types()
                .iter()
                .find(|kind| kind.as_str() == name)
        })?;
        if !names.windows(2).all(|pair| pair[0] < pair[1]) {
            return None;
        }
        let (records, []) = p.0.as_chunks::<{ Edge::WIDTH }>() else {
            return None;
        };
        let edges: Vec<_> = records
            .iter()
            .map(|bytes| {
                let mut p = Unpack(bytes);
                let target = p.entity()?;
                let variant = p.byte()?;
                let name = p.number()?;
                let kind = match (variant, name) {
                    (0, 0) => Kind::Parent,
                    (1, name) => Kind::Relation((*names.get(usize::try_from(name).ok()?)?).clone()),
                    _ => return None,
                };
                Some(Edge {
                    target,
                    kind,
                    source: p.entity()?,
                })
            })
            .collect::<Option<_>>()?;
        edges
            .windows(2)
            .all(|pair| pair[0] < pair[1])
            .then_some(Self(edges))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_refuse_unknown_tags_nonzero_padding_and_reversed_records() {
        let schema = Schema::format_1();
        let target = EntityId::from_bytes([1; 32]);
        let table = Edges(vec![
            Edge {
                target,
                kind: Kind::Parent,
                source: EntityId::from_bytes([2; 32]),
            },
            Edge {
                target,
                kind: Kind::Parent,
                source: EntityId::from_bytes([3; 32]),
            },
        ]);
        let encoded = table.encode();
        assert!(Edges::decode(&schema, &encoded).is_some());
        for position in [8 + 32, 8 + 32 + 1] {
            let mut bytes = encoded.clone();
            bytes[position] = 2;
            assert!(Edges::decode(&schema, &bytes).is_none());
        }
        let mut reversed = encoded;
        reversed[8..].rotate_left(Edge::WIDTH);
        assert!(Edges::decode(&schema, &reversed).is_none());
    }
}
