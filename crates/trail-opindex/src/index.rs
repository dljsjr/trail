use std::{
    collections::{HashMap, HashSet, hash_map::Entry as MapEntry},
    iter,
    path::PathBuf,
};

use trail_conflict_detect::{Causality, NotIntroduced};
use trail_id::OpId;
use trail_object_id::ObjectId;
use trail_op::Record;
use trail_store::{HistoryCommit, HistoryReader, HistoryTree, Store};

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

struct Pending {
    id: ObjectId,
    commit: HistoryCommit,
    // Visit the parents from last to first; the index records their original order.
    positions: Vec<Position>,
}

impl Pending {
    fn read(history: &HistoryReader<'_>, id: ObjectId) -> Result<Self, Error> {
        let commit = history.commit(id)?;
        let positions = Vec::with_capacity(commit.parents.len());
        Ok(Self {
            id,
            commit,
            positions,
        })
    }

    fn next_parent(&self) -> Option<ObjectId> {
        self.commit
            .parents
            .iter()
            .rev()
            .nth(self.positions.len())
            .copied()
    }
}

impl OpIndex {
    /// Reads the index file in `directory` and adds what the local refs hold that
    /// it lacks. A file that isn't a consistent history of those refs is
    /// built again from them. `report` hears of a file that can't be saved.
    pub fn load(
        directory: PathBuf,
        report: impl Fn(&SaveError) + 'static,
        store: &Store,
    ) -> Result<Self, Error> {
        let mut index = Self {
            graph: Graph::new(),
            tip: None,
            unsaved: Vec::new(),
            file: File::new(directory, report),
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
                        .is_some()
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
        let tip = store.tip()?;
        let position = self.walk(store, tip)?;
        self.tip = Some((tip, position));
        self.unsaved.push(Entry::Tip(tip));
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
        let mut trees = HashMap::new();
        let mut waiting = Vec::new();
        let mut next = Pending::read(history, tip)?;
        loop {
            if let Some(parent) = next.next_parent() {
                if let Some(position) = self.graph.position(parent) {
                    next.positions.push(position);
                } else {
                    waiting.push(next);
                    next = Pending::read(history, parent)?;
                }
                continue;
            }

            let position = self.record(history, &mut trees, next)?;
            let Some(mut child) = waiting.pop() else {
                return Ok(position);
            };
            child.positions.push(position);
            next = child;
        }
    }

    /// Adds `commit`, whose parents the graph holds, and what it introduced.
    fn record(
        &mut self,
        history: &HistoryReader<'_>,
        trees: &mut HashMap<ObjectId, HistoryTree>,
        pending: Pending,
    ) -> Result<Position, Error> {
        let Pending {
            id,
            commit: HistoryCommit { tree, parents },
            mut positions,
        } = pending;
        let introduced = introduced(history, trees, id, tree, &parents)?;
        trees.insert(id, tree);
        positions.reverse();
        let position = self.graph.add(id, positions);
        self.unsaved.push(Entry::Commit { id, parents });
        for operation in introduced {
            self.graph.introduce(operation, position);
            self.unsaved.push(Entry::Introduced {
                operation,
                commit: id,
            });
        }
        Ok(position)
    }
}

/// The operations that `commit` holds and none of its parents does.
fn introduced(
    history: &HistoryReader<'_>,
    trees: &mut HashMap<ObjectId, HistoryTree>,
    commit: ObjectId,
    tree: HistoryTree,
    parents: &[ObjectId],
) -> Result<Vec<OpId>, Error> {
    let mut added = |parent| -> Result<Vec<OpId>, Error> {
        let before = match parent {
            None => None,
            Some(parent) => Some(match trees.entry(parent) {
                MapEntry::Occupied(seen) => *seen.get(),
                MapEntry::Vacant(missing) => *missing.insert(history.commit(parent)?.tree),
            }),
        };
        let mut ids = Vec::new();
        for (ty, entity, records) in history.added(before, tree)? {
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
    fn introducers(
        &self,
        record: &Record,
    ) -> Result<impl Iterator<Item = Position> + Clone + '_, NotIntroduced> {
        let mut introducers = self
            .graph
            .introducers(record.id())
            .iter()
            .copied()
            .filter(|&commit| self.within.contains(commit));
        let first = introducers.next().ok_or(NotIntroduced(record.id()))?;
        Ok(iter::once(first).chain(introducers))
    }
}

impl Causality for History<'_> {
    type Error = NotIntroduced;

    fn precedes(&self, a: &Record, b: &Record) -> Result<bool, NotIntroduced> {
        let (of_a, mut of_b) = (self.introducers(a)?, self.introducers(b)?);
        let first_in_log_order = a.log_order() < b.log_order();
        Ok(of_b.all(|later| {
            of_a.clone().any(|earlier| {
                if earlier == later {
                    first_in_log_order
                } else {
                    self.graph.is_proper_ancestor(earlier, later)
                }
            })
        }))
    }
}
