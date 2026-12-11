use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap, HashSet, hash_map::Entry},
    rc::Rc,
};

use trail_conflict_detect::{Causality, NotIntroduced};
use trail_id::OpId;
use trail_object_id::ObjectId;
use trail_op::Record;
use trail_recovery::Classified;
use trail_store::{EntityCommit, EntityHistory, EntityLog, MergeLog, StoredLog};

#[cfg(test)]
mod tests;

/// Answers causality from the introducing commits of the later operation.
pub(crate) struct TreeOrder<'repo, 'merge> {
    tips: [ObjectId; 2],
    added: [&'merge BTreeSet<OpId>; 2],
    walk: RefCell<Walk<'repo, 'merge>>,
}

struct Walk<'repo, 'merge> {
    history: EntityHistory<'repo>,
    unseeded: Option<[&'merge StoredLog; 2]>,
    commits: HashMap<ObjectId, Rc<EntityCommit>>,
    introduced: HashMap<OpId, Vec<Rc<Introduction>>>,
}

struct Introduction {
    at: EntityLog,
    parents: Vec<EntityLog>,
}

impl<'repo, 'merge> TreeOrder<'repo, 'merge> {
    pub(crate) fn new(history: EntityHistory<'repo>, merge: &MergeLog<'merge>) -> Self {
        Self {
            tips: merge.tips,
            added: merge.added,
            walk: RefCell::new(Walk {
                history,
                unseeded: Some(merge.inputs),
                commits: HashMap::new(),
                introduced: HashMap::new(),
            }),
        }
    }

    fn only_tip(&self, id: OpId) -> Option<(ObjectId, &BTreeSet<OpId>)> {
        self.tips
            .into_iter()
            .zip(self.added)
            .find(|(_, group)| group.contains(&id))
    }
}

impl Causality for TreeOrder<'_, '_> {
    type Error = Classified;

    fn precedes(&self, a: &Record, b: &Record) -> Result<bool, Classified> {
        let later = self.only_tip(b.id());
        // A tip that holds b but not a reaches at least one introduction
        // of b at which a was absent.
        if let Some((tip, _)) = self.only_tip(a.id())
            && later.map(|(tip, _)| tip) != Some(tip)
        {
            return Ok(false);
        }
        let mut walk = self.walk.borrow_mut();
        if !walk.introduced.contains_key(&b.id()) {
            match later {
                Some((tip, group)) => walk.follow([tip], group.clone())?,
                None => walk.follow(self.tips, BTreeSet::from([b.id()]))?,
            }
        }
        let Walk {
            introduced,
            history,
            ..
        } = &mut *walk;
        let places = introduced.get(&b.id()).ok_or(NotIntroduced(b.id()))?;
        for place in places {
            if a.log_order() < b.log_order() && history.contains(place.at, a)? {
                continue;
            }
            let mut held = false;
            for &parent in &place.parents {
                if history.contains(parent, a)? {
                    held = true;
                    break;
                }
            }
            if !held {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

impl Walk<'_, '_> {
    fn commit(&mut self, id: ObjectId) -> Result<Rc<EntityCommit>, trail_store::Error> {
        let view = match self.commits.entry(id) {
            Entry::Occupied(view) => view.into_mut(),
            Entry::Vacant(view) => view.insert(Rc::new(self.history.commit(id)?)),
        };
        Ok(Rc::clone(view))
    }

    fn follow(
        &mut self,
        tips: impl IntoIterator<Item = ObjectId>,
        requested: BTreeSet<OpId>,
    ) -> Result<(), Classified> {
        for tip in self.unseeded.take().into_iter().flatten() {
            self.history.seed(tip)?;
        }
        let mut seen = HashSet::new();
        let mut pending: Vec<_> = tips
            .into_iter()
            .map(|tip| (tip, requested.clone()))
            .collect();
        while let Some((id, mut held)) = pending.pop() {
            let Some(&one) = held.first() else {
                continue;
            };
            if !seen.insert(id) {
                continue;
            }
            let commit = self.commit(id)?;
            let at = commit.log.ok_or(NotIntroduced(one))?;
            let mut parents = Vec::new();
            let mut absent = None::<BTreeSet<OpId>>;
            for &parent in &commit.parents {
                let Some(log) = self.commit(parent)?.log else {
                    continue;
                };
                let added = self.history.additions(log, at)?;
                absent = Some(match absent {
                    None => added.clone(),
                    Some(mut earlier) => {
                        earlier.retain(|operation| added.contains(operation));
                        earlier
                    }
                });
                parents.push((parent, log, added));
            }
            let here = match &absent {
                Some(absent) => absent.intersection(&held).copied().collect(),
                None => held.iter().copied().collect::<Vec<_>>(),
            };
            if !here.is_empty() {
                let place = Rc::new(Introduction {
                    at,
                    parents: parents.iter().map(|(_, log, _)| *log).collect(),
                });
                for id in here {
                    self.introduced
                        .entry(id)
                        .or_default()
                        .push(Rc::clone(&place));
                }
            }
            // A parent's operations are a subset of the child's. Whatever
            // path reaches it, it gets exactly the requested ops it holds.
            let mut parents = parents.into_iter().peekable();
            while let Some((parent, _, added)) = parents.next() {
                let mut inherited = if parents.peek().is_some() {
                    held.clone()
                } else {
                    std::mem::take(&mut held)
                };
                for id in added {
                    inherited.remove(&id);
                }
                if !inherited.is_empty() {
                    pending.push((parent, inherited));
                }
            }
        }
        Ok(())
    }
}
