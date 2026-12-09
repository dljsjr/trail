use nonempty::NonEmpty;
use trail_id::OpId;
use trail_op::Record;

use crate::chunk::ends_after;
use crate::{ChunkName, Error, check_distinct, fill_chunk, index, name_of, read_checked_chunk};
struct Level {
    last: ChunkName,
    count: usize,
}

pub struct Tail {
    levels: NonEmpty<Level>,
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
        let records = read_checked_chunk(&levels.last().last, &bytes)?;
        let tip = records.last();
        let complete = ends_after(tip.id(), bytes.len());
        Ok(Self {
            levels,
            open_chunk: (!complete).then_some(bytes),
            root_first,
            tip: tip.log_order(),
        })
    }
}

fn read_spine(spine: Vec<Vec<ChunkName>>) -> Result<(NonEmpty<Level>, ChunkName), Error> {
    let (root, below) = spine.split_first().ok_or(Error::InvalidSpine)?;
    let (first, rest) = root.split_first().ok_or(Error::InvalidSpine)?;
    if !below.is_empty() && rest.is_empty() {
        return Err(Error::InvalidSpine);
    }

    let depth = spine.len();
    let mut levels = NonEmpty::new(read_level(first, rest, depth as u32)?);
    for (height, children) in (1..depth).rev().zip(below) {
        let (first, rest) = children.split_first().ok_or(Error::InvalidSpine)?;
        if &levels.last().last != first {
            return Err(Error::InvalidSpine);
        }
        levels.push(read_level(first, rest, height as u32)?);
    }
    Ok((levels, first.clone()))
}

fn read_level(first: &ChunkName, rest: &[ChunkName], height: u32) -> Result<Level, Error> {
    let mut last = first;
    for (index, next) in rest.iter().enumerate() {
        if last >= next || index::ends_after(height, last, index + 1) {
            return Err(Error::InvalidSpine);
        }
        last = next;
    }
    Ok(Level {
        last: last.clone(),
        count: rest.len() + 1,
    })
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
    /// The blob's parent directories relative to the entity directory.
    pub parents: Vec<ChunkName>,
    pub name: ChunkName,
    pub bytes: Vec<u8>,
}

/// Plans a combined change for one or more records in strict log order,
/// all after the existing tip. The caller checks whether the entity may be
/// written. A single record changes one chunk and one tree at each level,
/// with the original entity tree reused if the index grows.
pub fn append(tail: Option<Tail>, records: &[Record]) -> Result<Append, Error> {
    let first = records.first().ok_or(Error::EmptyAppend)?;
    let mut previous = tail.as_ref().map(|tail| tail.tip);
    for record in records {
        let current = record.log_order();
        if previous.is_some_and(|tip| current <= tip) {
            return Err(Error::OutOfOrder(record.id()));
        }
        previous = Some(current);
    }

    let extending = tail.is_some();
    let (mut levels, root_first, mut open_chunk) = match tail {
        Some(tail) => (tail.levels, tail.root_first, tail.open_chunk),
        None => {
            let name = name_of(first);
            let levels = NonEmpty::new(Level {
                last: name.clone(),
                count: 1,
            });
            (levels, name, Some(Vec::new()))
        }
    };
    let mut graft_depth = 0;
    let mut remaining = records.iter().peekable();
    let mut chunks: Vec<ChunkWrite> = Vec::new();
    while let Some(first) = remaining.peek() {
        let mut bytes = if let Some(bytes) = open_chunk.take() {
            bytes
        } else {
            let name = name_of(first);
            check_distinct(&levels.last().last, &name)?;
            if push_chunk(&mut levels, &name) {
                graft_depth += 1;
                for chunk in &mut chunks {
                    chunk.parents.insert(0, root_first.clone());
                }
            }
            Vec::new()
        };
        fill_chunk(&mut bytes, &mut remaining);
        chunks.push(ChunkWrite {
            parents: levels
                .iter()
                .take(levels.len() - 1)
                .map(|level| level.last.clone())
                .collect(),
            name: levels.last().last.clone(),
            bytes,
        });
    }

    Ok(Append {
        chunks,
        graft_root_under: (extending && graft_depth > 0).then(|| vec![root_first; graft_depth]),
    })
}

fn push_chunk(levels: &mut NonEmpty<Level>, name: &ChunkName) -> bool {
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
    levels.insert(
        0,
        Level {
            last: name.clone(),
            count: 2,
        },
    );
    true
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
            levels: NonEmpty::new(Level {
                last: name.clone(),
                count: 1,
            }),
            open_chunk: None,
            root_first: name.clone(),
            tip: (2, old_id),
        };
        assert!(matches!(append(Some(tail), &[next]), Err(Error::NameCollision(n)) if n == name));
    }
}
