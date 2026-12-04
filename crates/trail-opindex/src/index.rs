use std::{collections::HashSet, path::PathBuf};

use trail_conflict_detect::{Causality, NotIntroduced};
use trail_id::OpId;
use trail_layout::StoreRef;
use trail_object_id::ObjectId;
use trail_op::{EntityType, Record};
use trail_store::Store;

use crate::{
    Error, SaveError,
    file::{Entry, File},
    graph::Graph,
};

/// The index of a clone, loaded.
pub struct OpIndex {
    graph: Graph,
    /// The commit that each entity ref was last indexed at.
    tips: Vec<(EntityType, ObjectId)>,
    unsaved: Vec<Entry>,
    file: File,
}

/// The causal order within the histories of the two tips of a merge.
pub struct History<'a> {
    graph: &'a Graph,
    /// Only the commits that the two tips reach count (storage spec 12.2).
    within: Vec<bool>,
}

impl OpIndex {
    /// Reads the index file at `path` and adds what the local refs hold that
    /// it lacks. A file that isn't a consistent history of those refs is
    /// built again from them (SDD 7.3). `report` hears of a file that can't
    /// be saved.
    pub fn load(
        path: PathBuf,
        report: impl Fn(&SaveError) + 'static,
        store: &Store,
    ) -> Result<Self, Error> {
        let mut index = Self {
            graph: Graph::new(),
            tips: Vec::new(),
            unsaved: Vec::new(),
            file: File::new(path, report),
        };
        let consistent = match index.file.read() {
            Some(entries) => index.replay(entries) && index.advance_to_refs(store)?,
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
    pub fn moved(&mut self, store: &Store, ty: EntityType, tip: ObjectId) -> Result<(), Error> {
        if self.advance(store, ty, tip)? {
            self.save();
        } else {
            self.rebuild(store)?;
        }
        Ok(())
    }

    pub fn causality(
        &mut self,
        store: &Store,
        ty: EntityType,
        tips: [ObjectId; 2],
    ) -> Result<History<'_>, Error> {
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

    /// Takes in the records of a file. Whether they are a consistent history,
    /// which records each commit once and after its parents. A write that
    /// appended to a file that lacked its parent breaks that.
    fn replay(&mut self, entries: impl IntoIterator<Item = Entry>) -> bool {
        entries.into_iter().all(|entry| match entry {
            Entry::Commit { id, parents } => {
                let added = self.graph.position(id).is_none()
                    && parents
                        .iter()
                        .all(|&parent| self.graph.position(parent).is_some());
                if added {
                    self.graph.add(id, &parents);
                }
                added
            }
            Entry::Introduced { operation, commit } => {
                let commit = self.graph.position(commit);
                commit.inspect(|&commit| self.graph.introduce(operation, commit));
                commit.is_some()
            }
            Entry::Tip { ty, commit } => self.follows(ty, commit),
        })
    }

    /// Records that the ref of `ty` was at `commit`. Whether that is a commit
    /// the index holds that descends from where the ref was before.
    fn follows(&mut self, ty: EntityType, commit: ObjectId) -> bool {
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
    fn advance(&mut self, store: &Store, ty: EntityType, tip: ObjectId) -> Result<bool, Error> {
        self.walk(store, ty, tip)?;
        if self.tips.contains(&(ty, tip)) {
            return Ok(true);
        }
        self.unsaved.push(Entry::Tip { ty, commit: tip });
        Ok(self.follows(ty, tip))
    }

    fn advance_to_refs(&mut self, store: &Store) -> Result<bool, Error> {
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
    fn rebuild(&mut self, store: &Store) -> Result<(), Error> {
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
    fn walk(&mut self, store: &Store, ty: EntityType, tip: ObjectId) -> Result<usize, Error> {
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
fn introduced(
    store: &Store,
    ty: EntityType,
    commit: ObjectId,
    parents: &[ObjectId],
) -> Result<Vec<OpId>, Error> {
    let added = |parent| -> Result<Vec<OpId>, Error> {
        let mut ids = Vec::new();
        for (entity, records) in store.added(ty, parent, commit)? {
            for record in records {
                trail_log::check_record_location(ty, entity, &record).map_err(|source| {
                    Error::Location {
                        entity,
                        commit,
                        source: Box::new(source),
                    }
                })?;
                ids.push(record.id());
            }
        }
        Ok(ids)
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

impl History<'_> {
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

impl Causality for History<'_> {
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
