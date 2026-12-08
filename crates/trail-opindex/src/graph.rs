//! Commits, their parents and generation numbers, and the commits that
//! introduced each operation.

use std::collections::HashMap;

use trail_id::OpId;
use trail_object_id::ObjectId;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Position(usize);

pub(crate) struct Reachable(Vec<bool>);

impl Reachable {
    pub fn contains(&self, position: Position) -> bool {
        self.0[position.0]
    }
}

pub(crate) struct Graph {
    commits: Vec<Commit>,
    positions: HashMap<ObjectId, Position>,
    introducers: HashMap<OpId, Vec<Position>>,
}

struct Commit {
    parents: Vec<Position>,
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

    pub fn position(&self, id: ObjectId) -> Option<Position> {
        self.positions.get(&id).copied()
    }

    /// Where each of `parents` is, or the last of them that the graph lacks.
    pub fn positions(&self, parents: &[ObjectId]) -> Result<Vec<Position>, ObjectId> {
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
    pub fn add(&mut self, id: ObjectId, parents: Vec<Position>) -> Position {
        let generation = 1 + parents
            .iter()
            .map(|parent| self.commits[parent.0].generation)
            .max()
            .unwrap_or(0);
        let position = Position(self.commits.len());
        self.commits.push(Commit {
            parents,
            generation,
        });
        self.positions.insert(id, position);
        position
    }

    pub fn introduce(&mut self, operation: OpId, commit: Position) {
        self.introducers.entry(operation).or_default().push(commit);
    }

    pub fn introducers(&self, operation: OpId) -> &[Position] {
        self.introducers.get(&operation).map_or(&[], Vec::as_slice)
    }

    /// Which commits are among `tips` or are ancestors of one.
    pub fn reachable(&self, tips: &[Position]) -> Reachable {
        let mut reached = vec![false; self.commits.len()];
        let mut pending = tips.to_vec();
        while let Some(position) = pending.pop() {
            if !std::mem::replace(&mut reached[position.0], true) {
                pending.extend(&self.commits[position.0].parents);
            }
        }
        Reachable(reached)
    }

    pub fn is_proper_ancestor(&self, ancestor: Position, of: Position) -> bool {
        let floor = self.commits[ancestor.0].generation;
        let mut seen = vec![false; self.commits.len()];
        let mut pending = vec![of];
        while let Some(position) = pending.pop() {
            for &parent in &self.commits[position.0].parents {
                if parent == ancestor {
                    return true;
                }
                if self.commits[parent.0].generation > floor
                    && !std::mem::replace(&mut seen[parent.0], true)
                {
                    pending.push(parent);
                }
            }
        }
        false
    }
}
