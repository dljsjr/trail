use std::iter::repeat_n;

use trail_id::OpId;
use trail_op::Record;

use crate::{ChunkName, Entry, Error, Log, check_distinct, index, name_of, order, push_line};

pub struct Tail {
    path: Vec<ChunkName>,
    bytes: Vec<u8>,
    complete_chunk: bool,
    complete_nodes: usize,
    root_name: ChunkName,
    tip: (u64, OpId),
}

impl Tail {
    /// Reads the right edge of an existing log. The spine contains each
    /// directory's ordered child names, from the root to the last chunk's
    /// parent. The rest of the log must already be known to be canonical.
    pub fn read(spine: Vec<Vec<ChunkName>>, bytes: Vec<u8>) -> Result<Self, Error> {
        let (path, root_name, complete_nodes) = read_spine(spine)?;
        let name = path.last().expect("spine includes the root").clone();
        let input = [Entry::Chunk { name, bytes }];
        let log = Log::read(&input)?;
        let [Entry::Chunk { bytes, .. }] = input else {
            unreachable!("only the last chunk is read")
        };
        let tip = log.records().last().expect("the last chunk holds records");
        let complete_chunk = trail_chunking::ends_after(tip.id(), bytes.len());
        Ok(Self {
            path,
            bytes,
            complete_chunk,
            complete_nodes,
            root_name,
            tip: order(tip),
        })
    }
}

fn read_spine(spine: Vec<Vec<ChunkName>>) -> Result<(Vec<ChunkName>, ChunkName, usize), Error> {
    let (root, below) = spine.split_first().ok_or(Error::InvalidSpine)?;
    let root_name = root.first().cloned().ok_or(Error::InvalidSpine)?;
    if (!below.is_empty() && root.len() < 2)
        || spine
            .windows(2)
            .any(|pair| pair[0].last() != pair[1].first())
    {
        return Err(Error::InvalidSpine);
    }

    let mut path = Vec::with_capacity(spine.len());
    let mut complete_nodes = 0;
    for (i, children) in spine.into_iter().rev().enumerate() {
        let last = children.last().ok_or(Error::InvalidSpine)?;
        let height = (i + 1) as u32;
        if children
            .windows(2)
            .enumerate()
            .any(|(j, pair)| pair[0] >= pair[1] || index::ends_after(height, &pair[0], j + 1))
        {
            return Err(Error::InvalidSpine);
        }
        if complete_nodes == i && index::ends_after(height, last, children.len()) {
            complete_nodes += 1;
        }
        path.push(last.clone());
    }
    path.reverse();
    Ok((path, root_name, complete_nodes))
}

#[derive(Debug, PartialEq, Eq)]
pub struct Append {
    /// The path to write, relative to the entity directory. Only the trees
    /// on this path need to be written.
    pub path: Vec<ChunkName>,
    pub bytes: Vec<u8>,
    /// If the index grew, the old entity tree becomes an unchanged index
    /// node under this name, alongside the new path.
    pub graft_root_under: Option<ChunkName>,
}

/// Plans a write for one record that follows the current tip in log order.
pub fn append(tail: Option<&Tail>, record: &Record) -> Result<Append, Error> {
    let (path, mut bytes, graft_root_under) = match tail {
        Some(tail) if order(record) <= tail.tip => return Err(Error::OutOfOrder(record.id())),
        Some(tail) if !tail.complete_chunk => (tail.path.clone(), tail.bytes.clone(), None),
        Some(tail) => {
            let name = name_of(record);
            check_distinct(tail.path.last().expect("a tail has a last chunk"), &name)?;
            // A new child propagates upward only through completed nodes.
            let depth = tail.path.len();
            let new_branch_len = tail.complete_nodes + 1;
            let keep = depth.saturating_sub(new_branch_len);
            let path = tail.path[..keep]
                .iter()
                .cloned()
                .chain(repeat_n(name, new_branch_len))
                .collect();
            let graft = (new_branch_len > depth).then(|| tail.root_name.clone());
            (path, Vec::new(), graft)
        }
        None => (vec![name_of(record)], Vec::new(), None),
    };
    push_line(&mut bytes, record);
    Ok(Append {
        path,
        bytes,
        graft_root_under,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_append_cannot_overwrite_a_closed_chunk_with_a_colliding_name() {
        let next = Record::parse(br#"{"entity":"0000000000000000000000000000000000000000000000000000","lamport":2,"op":"future_op","payload":{},"type":"task","v":2}"#).unwrap();
        let name = name_of(&next);
        let id = next.id().to_string();
        let old_id: OpId = format!("{}{}", &id[..16], "0".repeat(36)).parse().unwrap();
        assert!(old_id < next.id());
        let tail = Tail {
            path: vec![name.clone()],
            bytes: Vec::new(),
            complete_chunk: true,
            complete_nodes: 0,
            root_name: name.clone(),
            tip: (2, old_id),
        };
        assert!(matches!(append(Some(&tail), &next), Err(Error::NameCollision(n)) if n == name));
    }
}
