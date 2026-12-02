use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use trail_board::{
    BoardRenderer, BoardTips, BoardView, CheckedFile, DriftScan, EditedFile, ReadCheck, ReadHeld,
    RenderError, RenderedPages,
};
use trail_discover::Location;
use trail_id::EntityId;
use trail_render_record::{FileEntry, Hash, Held, Intent, Pinned, Record, RecordFile, Tips};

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
    fn before_read(&mut self, entity: Option<EntityId>) -> Result<ReadCheck, RenderError> {
        self.target
            .as_ref()
            .map_or_else(
                || Ok(ReadCheck::Unchanged(Vec::new())),
                |target| target.check_read(entity),
            )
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

    fn after_import(
        &mut self,
        board: &BoardView,
        checked: Vec<CheckedFile>,
    ) -> Result<(), RenderError> {
        if let Some(target) = &self.target {
            let mut update = RenderUpdate::default();
            for checked in checked {
                let EditedFile {
                    relative,
                    entity,
                    bytes,
                    base,
                } = checked.file;
                let hash = Hash::of(&bytes);
                match checked.result {
                    Ok(()) => {
                        update.accepted.insert(relative, hash);
                    }
                    Err(reason) => {
                        update.pinned.insert(
                            relative,
                            Pinned {
                                entity,
                                base: base.as_ref().map(record_tips),
                                held: Some(Held {
                                    hash,
                                    reason: reason.to_string(),
                                }),
                            },
                        );
                    }
                }
            }
            target.render(board, Some(update))?;
        }
        Ok(())
    }
}

impl Target {
    fn check_read(&self, scope: Option<EntityId>) -> Result<ReadCheck, Error> {
        let Some(record) = self.record.load()? else {
            return Ok(if self.tasks_dir.exists() {
                ReadCheck::Changed
            } else {
                ReadCheck::Unchanged(Vec::new())
            });
        };
        let mut held = Vec::new();
        for path in recorded_paths(&record) {
            let entry = record.files.get(path);
            let pin = record.pinned.get(path);
            let entity = pin
                .map(|pin| pin.entity)
                .or_else(|| entry.map(|entry| entry.entity));
            if matches!((scope, entity), (Some(wanted), Some(actual)) if wanted != actual) {
                continue;
            }
            let file = self.tasks_dir.join(path);
            let current = current_hash(&file, entry, pin)?;
            match current {
                Some(hash) if known_hash(&record, path, hash) => {}
                Some(hash) => {
                    if let Some(pin) = pin
                        && let Some(saved) = &pin.held
                        && saved.hash == hash
                    {
                        held.push(ReadHeld {
                            entity: pin.entity,
                            path: file,
                            reason: saved.reason.clone(),
                        });
                    } else {
                        return Ok(ReadCheck::Changed);
                    }
                }
                None if pin.is_some() => return Ok(ReadCheck::Changed),
                None => {}
            }
        }
        Ok(ReadCheck::Unchanged(held))
    }

    fn scan(&self, tip: &RenderedPages) -> Result<DriftScan, Error> {
        let record = self.record.load()?;
        let mut paths: BTreeSet<_> = tip.keys().collect();
        if let Some(record) = &record {
            paths.extend(recorded_paths(record));
        }
        let mut changed = Vec::new();
        for path in paths {
            let entry = record.as_ref().and_then(|record| record.files.get(path));
            let pin = record.as_ref().and_then(|record| record.pinned.get(path));
            let file = self.tasks_dir.join(path);
            let current = current_hash(&file, entry, pin)?;
            let Some(current) = current else { continue };
            if record
                .as_ref()
                .is_some_and(|record| known_hash(record, path, current))
            {
                continue;
            }
            if entry.is_none()
                && tip
                    .get(path)
                    .is_some_and(|page| Hash::of(&page.bytes) == current)
            {
                continue;
            }
            let Some(entity) = pin
                .map(|pin| pin.entity)
                .or_else(|| entry.map(|entry| entry.entity))
                .or_else(|| tip.get(path).map(|page| page.entity))
            else {
                continue;
            };
            let base = match (pin, &record) {
                (Some(pin), _) => pin.base.as_ref(),
                (None, Some(record)) if entry.is_some() => Some(&record.tips),
                (None, Some(record)) => record
                    .intent
                    .as_ref()
                    .filter(|intent| intent.files.contains_key(path))
                    .map(|intent| &intent.tips),
                _ => None,
            };
            match std::fs::read(&file) {
                Ok(bytes) => changed.push(EditedFile {
                    relative: path.clone(),
                    entity,
                    bytes,
                    base: base.map(board_tips),
                }),
                Err(source) if source.kind() == ErrorKind::NotFound => {}
                Err(source) => {
                    return Err(trail_render_record::Error::Io { path: file, source }.into());
                }
            }
        }
        let recorded_tips = record
            .iter()
            .flat_map(|record| {
                [&record.tips]
                    .into_iter()
                    .chain(record.intent.iter().map(|intent| &intent.tips))
                    .chain(record.pinned.values().filter_map(|pin| pin.base.as_ref()))
            })
            .map(board_tips)
            .collect();
        Ok(DriftScan {
            directory: self.tasks_dir.clone(),
            recorded_tips,
            changed,
        })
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
        let tips = record_tips(&board.tips);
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

fn recorded_paths(record: &Record) -> BTreeSet<&String> {
    record
        .files
        .keys()
        .chain(record.pinned.keys())
        .chain(record.intent.iter().flat_map(|intent| intent.files.keys()))
        .collect()
}

fn known_hash(record: &Record, path: &str, hash: Hash) -> bool {
    record
        .files
        .get(path)
        .is_some_and(|entry| entry.hash == hash)
        || record
            .intent
            .as_ref()
            .and_then(|intent| intent.files.get(path))
            == Some(&hash)
}

fn current_hash(
    path: &std::path::Path,
    entry: Option<&FileEntry>,
    pin: Option<&Pinned>,
) -> Result<Option<Hash>, trail_render_record::Error> {
    match (entry, pin) {
        (Some(entry), None) => entry.current_hash(path),
        _ => Hash::of_file(path),
    }
}

fn board_tips(tips: &Tips) -> BoardTips {
    BoardTips {
        identities: tips.identities.clone(),
        tasks: tips.tasks.clone(),
        projects: tips.projects.clone(),
    }
}

fn record_tips(tips: &BoardTips) -> Tips {
    Tips {
        identities: tips.identities.clone(),
        tasks: tips.tasks.clone(),
        projects: tips.projects.clone(),
    }
}

#[derive(Default)]
struct RenderUpdate {
    accepted: BTreeMap<String, Hash>,
    pinned: BTreeMap<String, Pinned>,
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
