use std::{collections::HashSet, hash::Hash, path::Path};

use trail_backend::Backend;
use trail_id::OpId;
use trail_op::{EntityType, Record};
use trail_store::Store;

use crate::{Causality, Error, NotIntroduced, graph::Graph};

/// The index of a clone, loaded.
pub struct OpIndex<I> {
    graph: Graph<I>,
}

/// The causal order within the histories of the two tips of a merge.
pub struct History<'a, I> {
    graph: &'a Graph<I>,
    /// Only the commits that the two tips reach count (storage spec 12.2).
    within: Vec<bool>,
}

impl<I: Copy + Eq + Hash> OpIndex<I> {
    pub fn load<B: Backend<Id = I>>(_path: &Path, _store: &Store<B>) -> Result<Self, Error> {
        Ok(Self {
            graph: Graph::new(),
        })
    }

    pub fn causality<B: Backend<Id = I>>(
        &mut self,
        store: &Store<B>,
        ty: EntityType,
        tips: [I; 2],
    ) -> Result<History<'_, I>, Error> {
        let tips = [
            self.walk(store, ty, tips[0])?,
            self.walk(store, ty, tips[1])?,
        ];
        Ok(History {
            within: self.graph.reachable(&tips),
            graph: &self.graph,
        })
    }

    /// Adds `tip` and every commit before it that the index lacks, and returns
    /// where `tip` is.
    fn walk<B: Backend<Id = I>>(
        &mut self,
        store: &Store<B>,
        ty: EntityType,
        tip: I,
    ) -> Result<usize, Error> {
        let mut pending = vec![tip];
        while let Some(&commit) = pending.last() {
            if self.graph.position(commit).is_some() {
                pending.pop();
                continue;
            }
            let parents = store.parents(commit)?;
            let before = pending.len();
            pending.extend(
                parents
                    .iter()
                    .filter(|&&parent| self.graph.position(parent).is_none()),
            );
            if pending.len() == before {
                self.graph
                    .add(commit, &parents, introduced(store, ty, commit, &parents)?);
                pending.pop();
            }
        }
        Ok(self
            .graph
            .position(tip)
            .expect("the walk adds the tip that it starts from"))
    }
}

/// The operations that `commit` holds and none of its parents does (storage
/// spec 12.1).
fn introduced<B: Backend>(
    store: &Store<B>,
    ty: EntityType,
    commit: B::Id,
    parents: &[B::Id],
) -> Result<Vec<OpId>, Error> {
    let added = |parent| -> Result<Vec<OpId>, Error> {
        let records = store.added(ty, parent, commit)?;
        Ok(records.iter().map(Record::id).collect())
    };
    let Some((&first, others)) = parents.split_first() else {
        return added(None);
    };
    let mut introduced = added(Some(first))?;
    for &parent in others {
        let not_held: HashSet<OpId> = added(Some(parent))?.into_iter().collect();
        introduced.retain(|operation| not_held.contains(operation));
    }
    Ok(introduced)
}

impl<I: Copy + Eq + Hash> History<'_, I> {
    fn introducers(&self, record: &Record) -> Result<Vec<usize>, NotIntroduced> {
        let introducers: Vec<usize> = self
            .graph
            .introducers(record.id())
            .iter()
            .copied()
            .filter(|&commit| self.within[commit])
            .collect();
        if introducers.is_empty() {
            return Err(NotIntroduced(record.id()));
        }
        Ok(introducers)
    }
}

impl<I: Copy + Eq + Hash> Causality for History<'_, I> {
    fn precedes(&self, a: &Record, b: &Record) -> Result<bool, NotIntroduced> {
        let (of_a, of_b) = (self.introducers(a)?, self.introducers(b)?);
        let first_in_log_order = (a.lamport(), a.id()) < (b.lamport(), b.id());
        Ok(of_b.iter().all(|&later| {
            of_a.iter().any(|&earlier| {
                if earlier == later {
                    first_in_log_order
                } else {
                    self.graph.is_proper_ancestor(earlier, later)
                }
            })
        }))
    }
}
