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
    BlobRef(ObjectId),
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

    pub fn graft<'path>(
        &mut self,
        path: impl IntoIterator<Item = &'path [u8]>,
        tree: ObjectId,
    ) -> Result<(), Error> {
        self.replace();
        self.descend(path)?.base = Base::Grafted(tree);
        Ok(())
    }

    pub fn blob_ref(&mut self, name: &[u8], id: ObjectId) {
        self.children.insert(name.to_vec(), Edit::BlobRef(id));
    }

    pub fn blob<'path>(
        &mut self,
        path: impl IntoIterator<Item = &'path [u8]>,
        bytes: Vec<u8>,
    ) -> Result<(), Error> {
        let path = path.into_iter().collect::<Vec<_>>();
        let (name, parents) = path.split_last().ok_or(Error::TreePlan)?;
        self.descend(parents.iter().copied())?
            .children
            .insert(name.to_vec(), Edit::Blob(bytes));
        Ok(())
    }

    pub fn write(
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
                Edit::Blob(bytes) => (BLOB_MODE, backend.write_blob(guard, &bytes)?),
                Edit::BlobRef(id) => (BLOB_MODE, id),
                Edit::Tree(subtree) => (
                    TREE_MODE,
                    subtree.write(backend, guard, entries.get(&name).map(|&(_, id)| id))?,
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

    fn path(names: &[&'static str]) -> impl Iterator<Item = &'static [u8]> {
        names
            .iter()
            .map(|name| name.as_bytes())
            .collect::<Vec<_>>()
            .into_iter()
    }

    #[test]
    fn a_path_through_a_blob_is_refused() {
        let mut edits = TreeEdits::new();
        edits.blob(path(&["a"]), Vec::new()).unwrap();

        let result = edits.blob(path(&["a", "b"]), Vec::new());

        assert!(matches!(result, Err(Error::TreePlan)), "{result:?}");
    }

    #[test]
    fn a_blob_without_a_name_is_refused() {
        let result = TreeEdits::new().blob(path(&[]), Vec::new());

        assert!(matches!(result, Err(Error::TreePlan)), "{result:?}");
    }

    #[test]
    fn a_tree_with_nothing_to_hold_is_refused() {
        let repo = GixFixture::new();
        let backend = repo.open();
        let guard = backend.lock(|_| {}).unwrap();

        let result = TreeEdits::new().write(&backend, &guard, None);

        assert!(matches!(result, Err(Error::TreePlan)), "{result:?}");
    }
}
