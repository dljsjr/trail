use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use trail_board::{BoardRenderer, BoardView, DriftScan, RenderError, RenderUpdate, RenderedPages};
use trail_discover::Location;
use trail_render_record::{FileEntry, Hash, Intent, Record, RecordFile, Tips};

use crate::Error;
use crate::pages::pages;

/// Git and jj ignore every file in the directory, this file included.
const IGNORE_FILE: &[u8] = b"*\n";

/// Renders the board into the working tree that a command runs in. A bare
/// repository has no working tree, so its renderer does nothing.
pub struct Renderer {
    target: Option<Target>,
}

struct Target {
    tasks_dir: PathBuf,
    record: RecordFile,
}

impl Renderer {
    pub fn for_working_tree(location: &Location) -> Self {
        Renderer {
            target: location.work_tree().map(|work_tree| Target {
                tasks_dir: work_tree.join(".trail/tasks"),
                record: RecordFile::for_working_tree(location.common_dir(), work_tree),
            }),
        }
    }
}

impl BoardRenderer for Renderer {
    fn before_read(&mut self) -> Result<(), RenderError> {
        self.target
            .as_ref()
            .map_or(Ok(()), Target::stop_on_hand_edit)
            .map_err(Into::into)
    }

    fn after_write(&mut self, board: &BoardView) -> Result<(), RenderError> {
        self.target
            .as_ref()
            .map_or(Ok(()), |target| target.render(board, None))
            .map_err(Into::into)
    }

    fn pages(&self, board: &BoardView) -> Result<RenderedPages, RenderError> {
        self.target
            .as_ref()
            .map_or_else(|| Ok(BTreeMap::new()), |_| pages(board))
            .map_err(Into::into)
    }

    fn scan(&self, tip: &RenderedPages) -> Result<Option<DriftScan>, RenderError> {
        self.target
            .as_ref()
            .map(|target| target.scan(tip))
            .transpose()
            .map_err(Into::into)
    }

    fn after_import(&mut self, board: &BoardView, update: RenderUpdate) -> Result<(), RenderError> {
        if let Some(target) = &self.target {
            target.render(board, Some(update))?;
        }
        Ok(())
    }
}

impl Target {
    fn scan(&self, tip: &RenderedPages) -> Result<DriftScan, Error> {
        let record = self.record.load()?;
        let mut paths: BTreeSet<_> = tip.keys().collect();
        if let Some(record) = &record {
            paths.extend(record.files.keys());
            paths.extend(record.pinned.keys());
        }
        let mut changed = BTreeMap::new();
        for path in paths {
            let entry = record.as_ref().and_then(|record| record.files.get(path));
            let intended = record
                .as_ref()
                .and_then(|record| record.intent.as_ref())
                .and_then(|intent| intent.files.get(path));
            let file = self.tasks_dir.join(path);
            let current = match entry {
                Some(entry) => entry.current_hash(&file)?,
                None => Hash::of_file(&file)?,
            };
            let Some(current) = current else { continue };
            if entry.is_some_and(|entry| entry.hash == current) || intended == Some(&current) {
                continue;
            }
            if entry.is_none()
                && tip
                    .get(path)
                    .is_some_and(|page| Hash::of(&page.bytes) == current)
            {
                continue;
            }
            match std::fs::read(&file) {
                Ok(bytes) => {
                    changed.insert(path.clone(), bytes);
                }
                Err(source) if source.kind() == ErrorKind::NotFound => {}
                Err(source) => {
                    return Err(trail_render_record::Error::Io { path: file, source }.into());
                }
            }
        }
        Ok(DriftScan {
            directory: self.tasks_dir.clone(),
            record,
            changed,
        })
    }
    /// Stops at the first rendered file that holds bytes that neither the
    /// record nor an interrupted render's intent accounts for.
    fn stop_on_hand_edit(&self) -> Result<(), Error> {
        let Some(record) = self.record.load()? else {
            return Ok(());
        };
        let intended = record.intent.iter().flat_map(|intent| intent.files.keys());
        self.refuse_hand_edits(
            &record,
            record.files.keys().chain(intended),
            &BTreeMap::new(),
        )
    }

    /// A file that holds an unimported value is never replaced or removed
    /// (SDD 4.6, E3 rule 4). A deleted file is not an edit: the next render
    /// writes it again.
    fn refuse_hand_edits<'a>(
        &self,
        record: &Record,
        paths: impl IntoIterator<Item = &'a String>,
        accepted: &BTreeMap<String, Hash>,
    ) -> Result<(), Error> {
        for path in paths {
            let file = self.tasks_dir.join(path);
            let entry = record.files.get(path);
            let intended = record
                .intent
                .as_ref()
                .and_then(|intent| intent.files.get(path));
            if entry.is_none() && intended.is_none() {
                continue;
            }
            let current = match entry {
                Some(entry) => entry.current_hash(&file)?,
                None => Hash::of_file(&file)?,
            };
            if current.is_some_and(|hash| {
                entry.is_none_or(|entry| hash != entry.hash)
                    && Some(&hash) != intended
                    && accepted.get(path) != Some(&hash)
            }) {
                return Err(Error::HandEdited { path: file });
            }
        }
        Ok(())
    }

    /// Writes the pages that differ from the recorded files and removes the
    /// recorded files that have no page now. The intent goes into the record
    /// first and the final record last, so that a crash in between leaves a
    /// record that explains every file on disk.
    fn render(&self, board: &BoardView, update: Option<RenderUpdate>) -> Result<(), Error> {
        let pages = pages(board)?;
        let tips = board.tips.clone();
        let old = self.record.load()?.unwrap_or_else(nothing_rendered);
        let update = update.unwrap_or_else(|| RenderUpdate {
            pinned: old.pinned.clone(),
            ..Default::default()
        });
        let Plan {
            mut kept,
            mut to_write,
            mut removed,
        } = self.plan(&pages, &old.files)?;
        for path in update.pinned.keys() {
            to_write.remove(path);
            removed.retain(|candidate| *candidate != path);
            if let Some(entry) = old.files.get(path) {
                kept.insert(path.clone(), entry.clone());
            }
        }
        self.refuse_hand_edits(
            &old,
            to_write.keys().chain(removed.iter().copied()),
            &update.accepted,
        )?;
        self.write_ignore_file()?;
        if to_write.is_empty()
            && removed.is_empty()
            && tips == old.tips
            && old.pinned == update.pinned
            && old.intent.is_none()
        {
            return Ok(());
        }

        self.record.save(&Record {
            intent: Some(Intent {
                tips: tips.clone(),
                files: to_write.clone(),
            }),
            ..old.clone()
        })?;
        for path in removed {
            self.remove(path)?;
        }
        for path in to_write.keys() {
            trail_atomic_write::write(&self.tasks_dir.join(path), &pages[path].bytes)?;
        }

        let now_ns = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let mut files: BTreeMap<_, _> = kept
            .into_iter()
            .map(|(path, entry)| (path, entry.refreshed(now_ns)))
            .collect();
        for (path, hash) in to_write {
            let file = self.tasks_dir.join(&path);
            let entry = FileEntry::of_file(pages[&path].entity, hash, &file, now_ns)?;
            files.insert(path, entry);
        }
        self.record.save(&Record {
            tips,
            intent: None,
            files,
            pinned: update.pinned,
        })?;
        Ok(())
    }

    fn write_ignore_file(&self) -> Result<(), Error> {
        let file = self.tasks_dir.join(".gitignore");
        if Hash::of_file(&file)? != Some(Hash::of(IGNORE_FILE)) {
            trail_atomic_write::write(&file, IGNORE_FILE)?;
        }
        Ok(())
    }

    fn plan<'a>(
        &self,
        pages: &RenderedPages,
        recorded: &'a BTreeMap<String, FileEntry>,
    ) -> Result<Plan<'a>, Error> {
        let mut kept = BTreeMap::new();
        let mut to_write = BTreeMap::new();
        for (path, page) in pages {
            let hash = Hash::of(&page.bytes);
            let file = self.tasks_dir.join(path);
            match recorded.get(path) {
                Some(entry) if entry.hash == hash && entry.current_hash(&file)? == Some(hash) => {
                    kept.insert(path.clone(), entry.clone());
                }
                _ => {
                    to_write.insert(path.clone(), hash);
                }
            }
        }
        let removed = recorded
            .keys()
            .filter(|path| !pages.contains_key(*path))
            .collect();
        Ok(Plan {
            kept,
            to_write,
            removed,
        })
    }

    fn remove(&self, path: &str) -> Result<(), Error> {
        let file = self.tasks_dir.join(path);
        match std::fs::remove_file(&file) {
            Err(source) if source.kind() != ErrorKind::NotFound => {
                Err(Error::Remove { path: file, source })
            }
            _ => Ok(()),
        }
    }
}

/// What a render changes: the recorded files that are still right, the pages
/// to write with the hash of their bytes, and the recorded paths to remove.
struct Plan<'a> {
    kept: BTreeMap<String, FileEntry>,
    to_write: BTreeMap<String, Hash>,
    removed: Vec<&'a String>,
}

fn nothing_rendered() -> Record {
    Record {
        tips: Tips {
            identities: None,
            tasks: None,
            projects: None,
        },
        intent: None,
        files: BTreeMap::new(),
        pinned: BTreeMap::new(),
    }
}
