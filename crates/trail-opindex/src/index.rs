use std::{collections::HashSet, fmt::Display, hash::Hash, path::PathBuf, str::FromStr};

use trail_backend::Backend;
use trail_id::OpId;
use trail_layout::StoreRef;
use trail_op::{EntityType, Record};
use trail_store::{Error, Store};

use crate::{
    Causality, NotIntroduced, SaveError,
    file::{Entry, File},
    graph::Graph,
};

/// The index of a clone, loaded.
pub struct OpIndex<I> {
    graph: Graph<I>,
    /// The commit that each entity ref was last indexed at.
    tips: Vec<(EntityType, I)>,
    unsaved: Vec<Entry<I>>,
    file: File,
}

/// The causal order within the histories of the two tips of a merge.
pub struct History<'a, I> {
    graph: &'a Graph<I>,
    /// Only the commits that the two tips reach count (storage spec 12.2).
    within: Vec<bool>,
}

impl<I: Copy + Eq + Hash + Display + FromStr> OpIndex<I> {
    /// Reads the index file at `path` and adds what the local refs hold that
    /// it lacks. A file that isn't a consistent history of those refs is
    /// built again from them (SDD 7.3). `report` hears of a file that can't
    /// be saved.
    pub fn load<B: Backend<Id = I>>(
        path: PathBuf,
        report: impl Fn(&SaveError) + 'static,
        store: &Store<B>,
    ) -> Result<Self, Error> {
        let mut index = Self {
            graph: Graph::new(),
            tips: Vec::new(),
            unsaved: Vec::new(),
            file: File::new(path, report),
        };
        let consistent = match index.file.read() {
            Some(blocks) => index.replay(store, blocks)? && index.advance_to_refs(store)?,
            None => false,
        };
        if consistent {
            index.save();
        } else {
            index.rebuild(store)?;
        }
        Ok(index)
    }

    /// Takes in what moved the ref of `ty` to `tip`: a fast-forward, an
    /// adoption, or a merge.
    pub fn moved<B: Backend<Id = I>>(
        &mut self,
        store: &Store<B>,
        ty: EntityType,
        tip: I,
    ) -> Result<(), Error> {
        if self.advance(store, ty, tip)? {
            self.save();
        } else {
            self.rebuild(store)?;
        }
        Ok(())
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
        self.save();
        Ok(History {
            within: self.graph.reachable(&tips),
            graph: &self.graph,
        })
    }

    /// Takes in the records of a file, and walks what a write recorded on top
    /// of commits that the file lacks. Whether they are a consistent history.
    fn replay<B: Backend<Id = I>>(
        &mut self,
        store: &Store<B>,
        blocks: Vec<Vec<Entry<I>>>,
    ) -> Result<bool, Error> {
        for block in blocks {
            let written = block.iter().find_map(|entry| match entry {
                Entry::Tip { ty, .. } => Some(*ty),
                _ => None,
            });
            for entry in block {
                match entry {
                    Entry::Commit { id, parents } => {
                        for &parent in &parents {
                            if self.graph.position(parent).is_none() {
                                // A recorded commit that Git no longer holds
                                // is left over from a rewrite.
                                let Some(ty) = written else {
                                    return Ok(false);
                                };
                                if self.walk(store, ty, parent).is_err() {
                                    return Ok(false);
                                }
                            }
                        }
                        self.graph.add(id, &parents);
                    }
                    Entry::Introduced { operation, commit } => {
                        let Some(commit) = self.graph.position(commit) else {
                            return Ok(false);
                        };
                        self.graph.introduce(operation, commit);
                    }
                    Entry::Tip { ty, commit } => {
                        if !self.follows(ty, commit) {
                            return Ok(false);
                        }
                    }
                }
            }
        }
        Ok(true)
    }

    /// Records that the ref of `ty` was at `commit`. Whether that is a commit
    /// the index holds that descends from where the ref was before.
    fn follows(&mut self, ty: EntityType, commit: I) -> bool {
        let Some(position) = self.graph.position(commit) else {
            return false;
        };
        let before = self.tips.iter().position(|&(of, _)| of == ty);
        let descends = before.is_none_or(|before| {
            let before = self
                .graph
                .position(self.tips[before].1)
                .expect("a held tip");
            before == position || self.graph.is_proper_ancestor(before, position)
        });
        match before {
            Some(before) => self.tips[before].1 = commit,
            None => self.tips.push((ty, commit)),
        }
        descends
    }

    /// Walks the ref of `ty` to `tip`. Whether the ref only moved forward.
    fn advance<B: Backend<Id = I>>(
        &mut self,
        store: &Store<B>,
        ty: EntityType,
        tip: I,
    ) -> Result<bool, Error> {
        self.walk(store, ty, tip)?;
        if self.tips.contains(&(ty, tip)) {
            return Ok(true);
        }
        self.unsaved.push(Entry::Tip { ty, commit: tip });
        Ok(self.follows(ty, tip))
    }

    fn advance_to_refs<B: Backend<Id = I>>(&mut self, store: &Store<B>) -> Result<bool, Error> {
        for ty in EntityType::ALL {
            if let Some(tip) = store.tip(StoreRef::Entity(ty))?
                && !self.advance(store, ty, tip)?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Builds the index again from the local refs and replaces the file.
    fn rebuild<B: Backend<Id = I>>(&mut self, store: &Store<B>) -> Result<(), Error> {
        self.graph = Graph::new();
        self.tips.clear();
        self.unsaved.clear();
        let forward = self.advance_to_refs(store)?;
        assert!(forward, "a new index has no tip that a ref could leave");
        self.file.replace(&std::mem::take(&mut self.unsaved));
        Ok(())
    }

    fn save(&mut self) {
        if !self.unsaved.is_empty() {
            self.file.append(&std::mem::take(&mut self.unsaved));
        }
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
                let introduced = introduced(store, ty, commit, &parents)?;
                let position = self.graph.add(commit, &parents);
                self.unsaved.push(Entry::Commit {
                    id: commit,
                    parents,
                });
                for operation in introduced {
                    self.graph.introduce(operation, position);
                    self.unsaved.push(Entry::Introduced { operation, commit });
                }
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
