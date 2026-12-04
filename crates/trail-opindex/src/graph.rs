//! Commits, their parents and generation numbers, and the commits that
//! introduced each operation.

use std::collections::HashMap;

use trail_id::OpId;
use trail_object_id::ObjectId;

pub(crate) struct Graph {
    commits: Vec<Commit>,
    positions: HashMap<ObjectId, usize>,
    introducers: HashMap<OpId, Vec<usize>>,
}

struct Commit {
    parents: Vec<usize>,
    /// One more than the highest generation of a parent, so that no commit
    /// reaches one of its own generation or a higher one.
    generation: u32,
}

impl Graph {
    pub fn new() -> Self {
        Self {
            commits: Vec::new(),
            positions: HashMap::new(),
            introducers: HashMap::new(),
        }
    }

    pub fn position(&self, id: ObjectId) -> Option<usize> {
        self.positions.get(&id).copied()
    }

    /// Where each of `parents` is, or the last of them that the graph lacks.
    pub fn positions(&self, parents: &[ObjectId]) -> Result<Vec<usize>, ObjectId> {
        let mut positions = parents
            .iter()
            .rev()
            .map(|&parent| self.position(parent).ok_or(parent))
            .collect::<Result<Vec<_>, _>>()?;
        positions.reverse();
        Ok(positions)
    }

    /// Adds a commit with its parents where [`Self::positions`] found them,
    /// and returns where it is.
    pub fn add(&mut self, id: ObjectId, parents: Vec<usize>) -> usize {
        let generation = 1 + parents
            .iter()
            .map(|&parent| self.commits[parent].generation)
            .max()
            .unwrap_or(0);
        let position = self.commits.len();
        self.commits.push(Commit {
            parents,
            generation,
        });
        self.positions.insert(id, position);
        position
    }

    pub fn introduce(&mut self, operation: OpId, commit: usize) {
        self.introducers.entry(operation).or_default().push(commit);
    }

    pub fn introducers(&self, operation: OpId) -> &[usize] {
        self.introducers.get(&operation).map_or(&[], Vec::as_slice)
    }

    /// Which commits are among `tips` or are ancestors of one.
    pub fn reachable(&self, tips: &[usize]) -> Vec<bool> {
        let mut reached = vec![false; self.commits.len()];
        let mut pending = tips.to_vec();
        while let Some(position) = pending.pop() {
            if !std::mem::replace(&mut reached[position], true) {
                pending.extend(&self.commits[position].parents);
            }
        }
        reached
    }

    pub fn is_proper_ancestor(&self, ancestor: usize, of: usize) -> bool {
        let floor = self.commits[ancestor].generation;
        let mut seen = vec![false; self.commits.len()];
        let mut pending = vec![of];
        while let Some(position) = pending.pop() {
            for &parent in &self.commits[position].parents {
                if parent == ancestor {
                    return true;
                }
                if self.commits[parent].generation > floor
                    && !std::mem::replace(&mut seen[parent], true)
                {
                    pending.push(parent);
                }
            }
        }
        false
    }
}
