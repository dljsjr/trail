use crate::{ChunkName, Entry, Error, check_distinct};

pub(crate) fn arrange(mut entries: Vec<Entry>) -> Result<Vec<Entry>, Error> {
    for pair in entries.windows(2) {
        check_distinct(pair[0].name(), pair[1].name())?;
    }
    let mut height = 1;
    loop {
        let groups = group(height, entries);
        if groups.len() <= 1 {
            return Ok(groups
                .into_iter()
                .flat_map(|(_, children)| children)
                .collect());
        }
        entries = groups
            .into_iter()
            .map(|(name, entries)| Entry::Index { name, entries })
            .collect();
        height += 1;
    }
}

/// The runs of `entries` that each become one node, with the name that the node
/// takes from its first entry.
fn group(height: u32, entries: Vec<Entry>) -> Vec<(ChunkName, Vec<Entry>)> {
    let mut groups = Vec::new();
    let mut open: Option<(ChunkName, Vec<Entry>)> = None;
    for entry in entries {
        let (_, children) = open.get_or_insert_with(|| (entry.name().clone(), Vec::new()));
        let last = ends_after(height, entry.name(), children.len() + 1);
        children.push(entry);
        if last {
            groups.extend(open.take());
        }
    }
    groups.extend(open);
    groups
}

const MIN_CHILDREN: usize = 32;
const MAX_CHILDREN: usize = 128;

pub(crate) fn ends_after(height: u32, name: &ChunkName, count: usize) -> bool {
    if count < MIN_CHILDREN {
        return false;
    }
    if count >= MAX_CHILDREN {
        return true;
    }

    let mut hasher = blake3::Hasher::new();
    hasher.update(&height.to_be_bytes());
    hasher.update(name.as_str().as_bytes());
    let hash = hasher.finalize();
    let [a, b, c, d, ..] = *hash.as_bytes();
    let draw = u32::from_be_bytes([a, b, c, d]);
    let threshold =
        ((count - MIN_CHILDREN) as u64 * (1 << 32)) / (MAX_CHILDREN - MIN_CHILDREN) as u64;
    u64::from(draw) < threshold
}

#[cfg(test)]
mod tests {
    use super::*;
    use trail_id::OpId;

    #[test]
    fn the_index_is_balanced_and_each_node_inherits_its_first_childs_name() {
        let id = OpId::of(b"index fixture");
        let sequence: Vec<_> = (1..=6_000).map(|n| ChunkName::new(n, id)).collect();
        let chunks = sequence
            .iter()
            .cloned()
            .map(|name| Entry::Chunk {
                name,
                bytes: Vec::new(),
            })
            .collect();
        let root = arrange(chunks).unwrap();

        fn check<'a>(entries: &'a [Entry], leaves: &mut Vec<&'a ChunkName>) -> usize {
            assert!(!entries.is_empty() && entries.len() <= 128);
            let depths: Vec<_> = entries
                .iter()
                .enumerate()
                .map(|(i, entry)| match entry {
                    Entry::Chunk { name, .. } => {
                        leaves.push(name);
                        0
                    }
                    Entry::Index {
                        name,
                        entries: children,
                    } => {
                        assert_eq!(name, children[0].name());
                        if i + 1 < entries.len() {
                            assert!(children.len() >= 32);
                        }
                        1 + check(children, leaves)
                    }
                })
                .collect();
            assert!(depths.iter().all(|&depth| depth == depths[0]));
            depths[0]
        }

        let mut leaves = Vec::new();
        assert!(check(&root, &mut leaves) >= 2);
        assert_eq!(leaves, sequence.iter().collect::<Vec<_>>());
    }

    #[test]
    fn chunks_with_colliding_names_cannot_be_stored() {
        let chunk = Entry::Chunk {
            name: ChunkName::new(1, OpId::of(b"chunk fixture")),
            bytes: Vec::new(),
        };
        assert!(matches!(
            arrange(vec![chunk.clone(), chunk]),
            Err(Error::NameCollision(_)),
        ));
    }

    #[test]
    fn node_boundaries_use_the_big_endian_height_and_draw() {
        // BLAKE3-256(00 00 00 01 || name) starts with 25 db 7b c6 and da 0d b9 9d, respectively.
        let low = "0000000000021-k3x9qa7bd2mfrt0e".parse().unwrap();
        let high = "0000000000024-k3x9qa7bd2mfrt0e".parse().unwrap();
        assert!(!ends_after(1, &low, 31));
        assert!(!ends_after(1, &low, 32));
        assert!(ends_after(1, &low, 80));
        assert!(!ends_after(1, &high, 80));
        assert!(ends_after(1, &high, 128));
    }
}
