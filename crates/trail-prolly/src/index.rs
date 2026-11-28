use crate::{ChunkName, Entry, Error};

pub(crate) fn arrange(mut entries: Vec<Entry>) -> Result<Vec<Entry>, Error> {
    if let Some(pair) = entries
        .windows(2)
        .find(|pair| pair[0].name() == pair[1].name())
    {
        return Err(Error::NameCollision(pair[0].name().clone()));
    }
    let mut height = 1;
    loop {
        let sizes = group_sizes(height, &entries);
        if sizes.len() == 1 {
            return Ok(entries);
        }
        let mut previous = entries.into_iter();
        entries = sizes
            .into_iter()
            .map(|size| {
                let children: Vec<_> = previous.by_ref().take(size).collect();
                Entry::Index {
                    name: children[0].name().clone(),
                    entries: children,
                }
            })
            .collect();
        height += 1;
    }
}

fn group_sizes(height: u32, entries: &[Entry]) -> Vec<usize> {
    let mut sizes = Vec::new();
    let mut size = 0;
    for entry in entries {
        size += 1;
        if ends_after(height, entry.name(), size) {
            sizes.push(std::mem::take(&mut size));
        }
    }
    if size > 0 {
        sizes.push(size);
    }
    sizes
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
    let draw = u32::from_be_bytes(hash.as_bytes()[..4].try_into().expect("four bytes"));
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
