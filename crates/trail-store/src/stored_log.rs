use trail_backend::{BLOB_MODE, Backend, TREE_MODE};
use trail_id::EntityId;
use trail_name::TypeName;
use trail_prolly::{ChunkName, Entry, Log, Tail};

use crate::{Error, StoredLog};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Chunk,
    Index,
}

pub(crate) struct Child<I> {
    pub name: ChunkName,
    pub id: I,
    pub kind: Kind,
}

pub(crate) fn read<B: Backend>(
    backend: &B,
    ty: &TypeName,
    entity: EntityId,
    tree: B::Id,
) -> Result<StoredLog, Error> {
    let read = || -> Result<_, Error> {
        let entries = read_entries(backend, tree)?;
        let log = Log::read(&entries)?;
        for record in log.records() {
            if record.entity() != entity || record.entity_type() != ty.as_str() {
                return Err(Error::WrongRecord(record.id()));
            }
        }
        Ok(StoredLog {
            entity_type: ty.clone(),
            entity,
            records: log.records().to_vec(),
        })
    };
    read().map_err(|source| Error::InvalidLog {
        entity,
        tree: tree.to_string(),
        source: Box::new(source),
    })
}

fn read_entries<B: Backend>(backend: &B, tree: B::Id) -> Result<Vec<Entry>, Error> {
    read_node(backend, tree)?
        .into_iter()
        .map(|child| match child.kind {
            Kind::Chunk => Ok(Entry::Chunk {
                name: child.name,
                bytes: backend.blob(child.id).map_err(Error::backend)?,
            }),
            Kind::Index => Ok(Entry::Index {
                name: child.name,
                entries: read_entries(backend, child.id)?,
            }),
        })
        .collect()
}

pub(crate) fn tail<B: Backend>(backend: &B, entity: EntityId, root: B::Id) -> Result<Tail, Error> {
    let read = || -> Result<_, Error> {
        let mut spine = Vec::new();
        let mut at = root;
        loop {
            let children = read_node(backend, at)?;
            let last = children
                .last()
                .ok_or_else(|| Error::EmptyTree(at.to_string()))?;
            let (id, kind) = (last.id, last.kind);
            if children.iter().any(|child| child.kind != kind) {
                return Err(Error::MixedNode(at.to_string()));
            }
            spine.push(children.into_iter().map(|child| child.name).collect());
            if kind == Kind::Chunk {
                let bytes = backend.blob(id).map_err(Error::backend)?;
                return Ok(Tail::read(spine, bytes)?);
            }
            at = id;
        }
    };
    read().map_err(|source| Error::InvalidLog {
        entity,
        tree: root.to_string(),
        source: Box::new(source),
    })
}

fn read_node<B: Backend>(backend: &B, tree: B::Id) -> Result<Vec<Child<B::Id>>, Error> {
    backend
        .tree(tree)
        .map_err(Error::backend)?
        .into_iter()
        .map(|entry| {
            let name = String::from_utf8_lossy(&entry.name);
            let kind = match entry.mode {
                BLOB_MODE => Kind::Chunk,
                TREE_MODE => Kind::Index,
                mode => {
                    return Err(Error::TreeMode {
                        tree: tree.to_string(),
                        entry: name.into(),
                        mode,
                    });
                }
            };
            let parsed = name.parse().map_err(|source| Error::ChunkName {
                tree: tree.to_string(),
                name: name.into_owned(),
                source,
            })?;
            Ok(Child {
                name: parsed,
                id: entry.id,
                kind,
            })
        })
        .collect()
}
