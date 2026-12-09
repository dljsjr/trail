use std::collections::BTreeMap;

use trail_backend_gix::{BLOB_MODE, Entry, Git, Guard, TREE_MODE};
use trail_object_id::ObjectId;

use crate::Error;

pub(crate) struct TreeEdits {
    base: Base,
    children: BTreeMap<Vec<u8>, Edit>,
}

enum Base {
    Inherit,
    Empty,
    Grafted(ObjectId),
}

enum Edit {
    Tree(TreeEdits),
    Blob(Vec<u8>),
    Reuse { mode: u16, id: ObjectId },
}

impl TreeEdits {
    pub fn new() -> Self {
        Self {
            base: Base::Inherit,
            children: BTreeMap::new(),
        }
    }

    pub fn descend<'path>(
        &mut self,
        path: impl IntoIterator<Item = &'path [u8]>,
    ) -> Result<&mut Self, Error> {
        let mut at = self;
        for name in path {
            let child = at
                .children
                .entry(name.to_vec())
                .or_insert_with(|| Edit::Tree(Self::new()));
            let Edit::Tree(subtree) = child else {
                return Err(Error::TreePlan);
            };
            at = subtree;
        }
        Ok(at)
    }

    pub fn replace(&mut self) {
        self.base = Base::Empty;
    }

    pub fn graft_under<'path>(
        &mut self,
        path: impl IntoIterator<Item = &'path [u8]>,
        tree: ObjectId,
    ) -> Result<(), Error> {
        self.replace();
        self.descend(path)?.base = Base::Grafted(tree);
        Ok(())
    }

    pub fn keep_blob(&mut self, name: &[u8], id: ObjectId) {
        self.children.insert(
            name.to_vec(),
            Edit::Reuse {
                mode: BLOB_MODE,
                id,
            },
        );
    }

    pub fn keep_tree(&mut self, name: &[u8], id: ObjectId) {
        self.children.insert(
            name.to_vec(),
            Edit::Reuse {
                mode: TREE_MODE,
                id,
            },
        );
    }

    pub fn blob(&mut self, name: &[u8], bytes: Vec<u8>) {
        self.children.insert(name.to_vec(), Edit::Blob(bytes));
    }

    pub fn write(
        self,
        backend: &Git,
        guard: &Guard,
        inherited: ObjectId,
    ) -> Result<ObjectId, Error> {
        self.write_directory(backend, guard, Some(inherited))
    }

    fn write_directory(
        self,
        backend: &Git,
        guard: &Guard,
        inherited: Option<ObjectId>,
    ) -> Result<ObjectId, Error> {
        let base = match self.base {
            Base::Empty => None,
            Base::Inherit => inherited,
            Base::Grafted(tree) => Some(tree),
        };
        if self.children.is_empty() {
            return base.ok_or(Error::TreePlan);
        }
        let mut entries = BTreeMap::new();
        if let Some(base) = base {
            for entry in backend.tree(base)? {
                entries.insert(entry.name, (entry.mode, entry.id));
            }
        }
        for (name, edit) in self.children {
            let (mode, id) = match edit {
                Edit::Blob(bytes) => (BLOB_MODE, backend.write_blob(guard, bytes)?),
                Edit::Reuse { mode, id } => (mode, id),
                Edit::Tree(subtree) => (
                    TREE_MODE,
                    subtree.write_directory(
                        backend,
                        guard,
                        entries.get(&name).map(|&(_, id)| id),
                    )?,
                ),
            };
            entries.insert(name, (mode, id));
        }
        let entries = entries
            .into_iter()
            .map(|(name, (mode, id))| Entry { name, mode, id })
            .collect();
        backend.write_tree(guard, entries).map_err(Error::from)
    }
}

#[cfg(test)]
mod tests {
    use trail_testkit::GixFixture;

    use super::*;

    #[test]
    fn a_grafted_directory_cannot_inherit_a_blob_as_a_tree() {
        let repo = GixFixture::new();
        let backend = repo.open();
        let guard = backend.lock(|_| {}).unwrap();
        let blob = backend.write_blob(&guard, b"not a tree").unwrap();
        let root = backend
            .write_tree(
                &guard,
                vec![Entry {
                    name: b"directory".to_vec(),
                    mode: TREE_MODE,
                    id: blob,
                }],
            )
            .unwrap();
        let mut edits = TreeEdits::new();
        edits.graft_under([b"graft".as_slice()], root).unwrap();
        edits
            .descend([b"graft".as_slice(), b"directory".as_slice()])
            .unwrap()
            .blob(b"history", b"change".to_vec());

        let result = edits.write(&backend, &guard, root);

        assert!(
            matches!(result, Err(Error::Backend(trail_backend_gix::Error::ReadObject { id, .. })) if id == blob),
            "{result:?}"
        );
    }
}
