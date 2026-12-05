use std::collections::{BTreeMap, BTreeSet};

use trail_id::EntityId;

type Edges = BTreeMap<EntityId, Vec<EntityId>>;

#[derive(Default)]
pub(super) struct Graph {
    outgoing: Edges,
    incoming: Edges,
}

impl Graph {
    pub(super) fn add_edge(&mut self, from: EntityId, to: EntityId) {
        self.outgoing.entry(from).or_default().push(to);
        self.incoming.entry(to).or_default().push(from);
    }

    /// In reverse finish order, each walk against the edges stays inside the
    /// start's component once earlier components are marked as visited.
    pub(super) fn cyclic_components(&self) -> Vec<Vec<EntityId>> {
        let mut components = Vec::new();
        let mut visited = BTreeSet::new();
        let mut pending = Vec::new();
        for start in self.finish_order().into_iter().rev() {
            if !visited.insert(start) {
                continue;
            }
            let mut members = Vec::new();
            pending.push(start);
            while let Some(id) = pending.pop() {
                members.push(id);
                pending.extend(
                    neighbors(&self.incoming, id)
                        .iter()
                        .copied()
                        .filter(|peer| visited.insert(*peer)),
                );
            }
            if members.len() > 1 || neighbors(&self.outgoing, start).contains(&start) {
                components.push(members);
            }
        }
        components
    }

    fn finish_order(&self) -> Vec<EntityId> {
        let mut order = Vec::new();
        let mut visited = BTreeSet::new();
        let mut path = Vec::new();
        for &start in self.outgoing.keys() {
            if !visited.insert(start) {
                continue;
            }
            path.push((start, neighbors(&self.outgoing, start).iter()));
            while let Some((id, peers)) = path.last_mut() {
                match peers.next() {
                    Some(&peer) if visited.insert(peer) => {
                        path.push((peer, neighbors(&self.outgoing, peer).iter()));
                    }
                    Some(_) => {}
                    None => {
                        order.push(*id);
                        path.pop();
                    }
                }
            }
        }
        order
    }
}

fn neighbors(edges: &Edges, id: EntityId) -> &[EntityId] {
    edges.get(&id).map_or(&[], Vec::as_slice)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deep_cycle_fits_on_a_small_thread_stack() {
        const LENGTH: u32 = 25_000;
        let worker = std::thread::Builder::new().stack_size(64 * 1024).spawn(|| {
            let id = |index: u32| {
                let mut bytes = [0; 32];
                bytes[..4].copy_from_slice(&index.to_be_bytes());
                EntityId::from_bytes(bytes)
            };
            let mut graph = Graph::default();
            for from in 0..LENGTH {
                graph.add_edge(id(from), id((from + 1) % LENGTH));
            }
            let components = graph.cyclic_components();
            assert!(matches!(components.as_slice(), [members] if members.len() == LENGTH as usize));
        });
        assert!(worker.is_ok_and(|worker| worker.join().is_ok()));
    }
}
