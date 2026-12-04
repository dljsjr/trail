use trail_id::OpId;
use trail_op::Record;

use crate::chunk::ends_after;
use crate::{ChunkName, Entry, Error, Log, check_distinct, fill_chunk, index, name_of};

#[derive(Clone)]
struct Level {
    last: ChunkName,
    count: usize,
}

pub struct Tail {
    levels: Vec<Level>,
    open_chunk: Option<Vec<u8>>,
    root_first: ChunkName,
    tip: (u64, OpId),
}

impl Tail {
    pub fn last_lamport(&self) -> u64 {
        self.tip.0
    }

    /// Reads the right edge of an existing log. The spine contains each
    /// directory's ordered child names, from the root to the last chunk's
    /// parent. The rest of the log must already be known to be canonical.
    pub fn read(spine: Vec<Vec<ChunkName>>, bytes: Vec<u8>) -> Result<Self, Error> {
        let (levels, root_first) = read_spine(spine)?;
        let name = levels
            .last()
            .expect("the spine includes the root")
            .last
            .clone();
        let input = [Entry::Chunk { name, bytes }];
        let log = Log::read(&input)?;
        let [Entry::Chunk { bytes, .. }] = input else {
            unreachable!("only the last chunk is read")
        };
        let tip = log.records().last().expect("the last chunk holds records");
        let complete = ends_after(tip.id(), bytes.len());
        Ok(Self {
            levels,
            open_chunk: (!complete).then_some(bytes),
            root_first,
            tip: tip.log_order(),
        })
    }
}

fn read_spine(spine: Vec<Vec<ChunkName>>) -> Result<(Vec<Level>, ChunkName), Error> {
    let (root, below) = spine.split_first().ok_or(Error::InvalidSpine)?;
    let root_first = root.first().cloned().ok_or(Error::InvalidSpine)?;
    if (!below.is_empty() && root.len() < 2)
        || spine
            .windows(2)
            .any(|pair| pair[0].last() != pair[1].first())
    {
        return Err(Error::InvalidSpine);
    }

    let depth = spine.len();
    let levels =
        spine
            .into_iter()
            .enumerate()
            .map(|(i, children)| {
                let height = (depth - i) as u32;
                if children.windows(2).enumerate().any(|(j, pair)| {
                    pair[0] >= pair[1] || index::ends_after(height, &pair[0], j + 1)
                }) {
                    return Err(Error::InvalidSpine);
                }
                Ok(Level {
                    last: children.last().cloned().ok_or(Error::InvalidSpine)?,
                    count: children.len(),
                })
            })
            .collect::<Result<_, _>>()?;
    Ok((levels, root_first))
}

#[derive(Debug, PartialEq, Eq)]
pub struct Append {
    /// Writes in log order. Apply each path by replacing the last entry at
    /// each level if the name matches, or creating the entry if it does not.
    pub chunks: Vec<ChunkWrite>,
    /// When the index grows, move the original entity tree to this path
    /// relative to the entity directory before applying the chunk writes.
    pub graft_root_under: Option<Vec<ChunkName>>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ChunkWrite {
    /// The blob's path relative to the entity directory.
    pub path: Vec<ChunkName>,
    pub bytes: Vec<u8>,
}

/// Plans a combined change for one or more records in strict log order,
/// all after the existing tip. The caller checks whether the entity may be
/// written. A single record changes one chunk and one tree at each level,
/// with the original entity tree reused if the index grows.
pub fn append(tail: Option<&Tail>, records: &[Record]) -> Result<Append, Error> {
    let first = records.first().ok_or(Error::EmptyAppend)?;
    let mut previous = tail.map(|tail| tail.tip);
    for record in records {
        let current = record.log_order();
        if previous.is_some_and(|tip| current <= tip) {
            return Err(Error::OutOfOrder(record.id()));
        }
        previous = Some(current);
    }

    let mut levels = tail.map_or_else(Vec::new, |tail| tail.levels.clone());
    let root_first = tail.map_or_else(|| name_of(first), |tail| tail.root_first.clone());
    let mut graft_depth = 0;
    let mut remaining = records.iter().peekable();
    let mut chunks: Vec<ChunkWrite> = Vec::new();
    let mut open_chunk = tail.and_then(|tail| tail.open_chunk.clone());
    while let Some(first) = remaining.peek() {
        let mut bytes = if let Some(bytes) = open_chunk.take() {
            bytes
        } else {
            let name = name_of(first);
            if let Some(level) = levels.last() {
                check_distinct(&level.last, &name)?;
            }
            if push_chunk(&mut levels, &name) {
                graft_depth += 1;
                for chunk in &mut chunks {
                    chunk.path.insert(0, root_first.clone());
                }
            }
            Vec::new()
        };
        fill_chunk(&mut bytes, &mut remaining);
        chunks.push(ChunkWrite {
            path: right_path(&levels),
            bytes,
        });
    }

    Ok(Append {
        chunks,
        graft_root_under: (tail.is_some() && graft_depth > 0)
            .then(|| vec![root_first; graft_depth]),
    })
}

fn right_path(levels: &[Level]) -> Vec<ChunkName> {
    levels.iter().map(|level| level.last.clone()).collect()
}

fn push_chunk(levels: &mut Vec<Level>, name: &ChunkName) -> bool {
    // A new child propagates upward only through completed nodes.
    for (i, level) in levels.iter_mut().rev().enumerate() {
        let complete = index::ends_after((i + 1) as u32, &level.last, level.count);
        level.last = name.clone();
        if !complete {
            level.count += 1;
            return false;
        }
        level.count = 1;
    }
    let grew = !levels.is_empty();
    levels.insert(
        0,
        Level {
            last: name.clone(),
            count: if grew { 2 } else { 1 },
        },
    );
    grew
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_append_cannot_overwrite_a_closed_chunk_with_a_colliding_name() {
        let next = Record::parse(br#"{"entity":"0000000000000000000000000000000000000000000000000000","lamport":2,"op":"set_body","payload":{},"source":"merge","ts":0,"type":"task","v":1}"#).unwrap();
        let name = name_of(&next);
        let id = next.id().to_string();
        let old_id: OpId = format!("{}{}", &id[..16], "0".repeat(36)).parse().unwrap();
        assert!(old_id < next.id());
        let tail = Tail {
            levels: vec![Level {
                last: name.clone(),
                count: 1,
            }],
            open_chunk: None,
            root_first: name.clone(),
            tip: (2, old_id),
        };
        assert!(matches!(append(Some(&tail), &[next]), Err(Error::NameCollision(n)) if n == name));
    }
}
