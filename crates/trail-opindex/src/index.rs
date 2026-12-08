use std::{collections::HashSet, path::PathBuf};

use trail_conflict_detect::{Causality, NotIntroduced};
use trail_id::OpId;
use trail_object_id::ObjectId;
use trail_op::Record;
use trail_store::{HistoryReader, Store};

use crate::{
    Error, SaveError,
    file::{Entry, File},
    graph::{Graph, Position, Reachable},
};

/// The index of a clone, loaded.
pub struct OpIndex {
    graph: Graph,
    tip: Option<(ObjectId, Position)>,
    unsaved: Vec<Entry>,
    file: File,
}

/// The causal order within the histories of the two tips of a merge.
pub struct History<'a> {
    graph: &'a Graph,
    /// Only the commits that the two tips reach count.
    within: Reachable,
}

impl OpIndex {
    /// Reads the index file at `path` and adds what the local refs hold that
    /// it lacks. A file that isn't a consistent history of those refs is
    /// built again from them. `report` hears of a file that can't be saved.
    pub fn load(
        path: PathBuf,
        report: impl Fn(&SaveError) + 'static,
        store: &Store,
    ) -> Result<Self, Error> {
        let mut index = Self {
            graph: Graph::new(),
            tip: None,
            unsaved: Vec::new(),
            file: File::new(path, report),
        };
        let consistent = match index.file.read() {
            Some(entries) => index.replay(entries) && index.advance(store, store.tip()?)?,
            None => false,
        };
        if consistent {
            index.save();
        } else {
            index.rebuild(store)?;
        }
        Ok(index)
    }

    /// Takes in what moved the data ref to `tip`: a fast-forward, an adoption,
    /// or a merge.
    pub fn moved(&mut self, store: &Store, tip: ObjectId) -> Result<(), Error> {
        if self.advance(store, tip)? {
            self.save();
        } else {
            self.rebuild(store)?;
        }
        Ok(())
    }

    pub fn causality(
        &mut self,
        store: &Store,
        [left, right]: [ObjectId; 2],
    ) -> Result<History<'_>, Error> {
        let tips = [self.walk(store, left)?, self.walk(store, right)?];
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
                self.graph.position(id).is_none()
                    && self
                        .graph
                        .positions(&parents)
                        .map(|parents| self.graph.add(id, parents))
                        .is_ok()
            }
            Entry::Introduced { operation, commit } => {
                let commit = self.graph.position(commit);
                commit.inspect(|&commit| self.graph.introduce(operation, commit));
                commit.is_some()
            }
            Entry::Tip(commit) => self
                .graph
                .position(commit)
                .is_some_and(|position| self.follows(commit, position)),
        })
    }

    fn follows(&mut self, commit: ObjectId, position: Position) -> bool {
        let before = self.tip.replace((commit, position));
        before.is_none_or(|(_, before)| {
            before == position || self.graph.is_proper_ancestor(before, position)
        })
    }

    fn advance(&mut self, store: &Store, tip: ObjectId) -> Result<bool, Error> {
        if self.tip.is_some_and(|(before, _)| before == tip) {
            return Ok(true);
        }
        let position = self.walk(store, tip)?;
        self.unsaved.push(Entry::Tip(tip));
        Ok(self.follows(tip, position))
    }

    /// Builds the index again from the local refs and replaces the file.
    fn rebuild(&mut self, store: &Store) -> Result<(), Error> {
        self.graph = Graph::new();
        self.tip = None;
        self.unsaved.clear();
        self.advance(store, store.tip()?)?;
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
    fn walk(&mut self, store: &Store, tip: ObjectId) -> Result<Position, Error> {
        if let Some(position) = self.graph.position(tip) {
            return Ok(position);
        }
        store.with_cached_history(|history| self.walk_missing(&history, tip))
    }

    fn walk_missing(
        &mut self,
        history: &HistoryReader<'_>,
        tip: ObjectId,
    ) -> Result<Position, Error> {
        // Each commit here waits for the one after it.
        let mut waiting = Vec::new();
        let mut next = (tip, history.parents(tip)?);
        loop {
            match self.graph.positions(&next.1) {
                Err(missing) => {
                    waiting.push(next);
                    next = (missing, history.parents(missing)?);
                }
                Ok(positions) => {
                    let (commit, parents) = next;
                    let position = self.record(history, commit, parents, positions)?;
                    let Some(child) = waiting.pop() else {
                        return Ok(position);
                    };
                    next = child;
                }
            }
        }
    }

    /// Adds `commit`, whose parents the graph holds, and what it introduced.
    fn record(
        &mut self,
        history: &HistoryReader<'_>,
        commit: ObjectId,
        parents: Vec<ObjectId>,
        positions: Vec<Position>,
    ) -> Result<Position, Error> {
        let introduced = introduced(history, commit, &parents)?;
        let position = self.graph.add(commit, positions);
        self.unsaved.push(Entry::Commit {
            id: commit,
            parents,
        });
        for operation in introduced {
            self.graph.introduce(operation, position);
            self.unsaved.push(Entry::Introduced { operation, commit });
        }
        Ok(position)
    }
}

/// The operations that `commit` holds and none of its parents does.
fn introduced(
    history: &HistoryReader<'_>,
    commit: ObjectId,
    parents: &[ObjectId],
) -> Result<Vec<OpId>, Error> {
    let added = |parent| -> Result<Vec<OpId>, Error> {
        let mut ids = Vec::new();
        for (ty, entity, records) in history.added(parent, commit)? {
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
    fn introducers(&self, record: &Record) -> Result<Vec<Position>, NotIntroduced> {
        let introducers: Vec<_> = self
            .graph
            .introducers(record.id())
            .iter()
            .copied()
            .filter(|&commit| self.within.contains(commit))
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
        let first_in_log_order = a.log_order() < b.log_order();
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
