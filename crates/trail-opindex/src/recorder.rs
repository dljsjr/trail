use std::path::PathBuf;

use trail_layout::StoreRef;
use trail_object_id::ObjectId;
use trail_op::Record;
use trail_store::{Movement, RefObserver};

use crate::{
    SaveError,
    file::{Entry, File},
};

/// Records each write in the index file as it moves its ref, without reading
/// the file (SDD 7.3). Other movements are left to [`crate::OpIndex::moved`],
/// which reads what they brought from Git.
pub struct Recorder {
    file: File,
}

impl Recorder {
    /// `report` hears of the file if it can't be saved.
    pub fn new(path: PathBuf, report: impl Fn(&SaveError) + 'static) -> Self {
        Self {
            file: File::new(path, report),
        }
    }
}

impl RefObserver for Recorder {
    fn moved(
        &mut self,
        name: StoreRef,
        old: Option<ObjectId>,
        new: ObjectId,
        movement: Movement<'_>,
    ) {
        let (StoreRef::Entity(ty), Movement::Write { appended }) = (name, movement) else {
            return;
        };
        let commit = Entry::Commit {
            id: new,
            parents: old.into_iter().collect(),
        };
        let introduced = appended
            .iter()
            .map(Record::id)
            .map(|operation| Entry::Introduced {
                operation,
                commit: new,
            });
        let tip = Entry::Tip { ty, commit: new };
        let entries: Vec<_> = [commit]
            .into_iter()
            .chain(introduced)
            .chain([tip])
            .collect();
        self.file.append(&entries);
    }
}
