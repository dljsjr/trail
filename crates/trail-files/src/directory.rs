use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use trail_commands::{
    CheckedFile, EditedFile, FileBase as EditBase, FilesByPath, HandEdits, ReadCheck, ReadHeld,
    StoreTips, StoreView, TaskFiles, TaskFilesError,
};
use trail_discover::Location;
use trail_file_manifest::{
    FileBase, FileEntry, Hash, Held, Manifest, ManifestFile, PinState, Pinned, Tips, WriteIntent,
};
use trail_id::EntityId;

use crate::Error;
use crate::format::format_contents;

/// Git and jj ignore every file in the directory, this file included.
const IGNORE_FILE: &[u8] = b"*\n";

/// Writes task files to the working tree that a command runs in. A bare
/// repository has no working tree, so there are no task files to write.
pub struct TaskDirectory {
    target: Option<Target>,
}

struct Target {
    tasks_dir: PathBuf,
    manifest: ManifestFile,
}

impl TaskDirectory {
    pub fn for_working_tree(location: &Location) -> Self {
        TaskDirectory {
            target: location.work_tree().map(|work_tree| Target {
                tasks_dir: work_tree.join(".trail/tasks"),
                manifest: ManifestFile::for_working_tree(location.common_dir(), work_tree),
            }),
        }
    }
}

impl TaskFiles for TaskDirectory {
    fn check_unchanged(&mut self, entity: Option<EntityId>) -> Result<ReadCheck, TaskFilesError> {
        self.target
            .as_ref()
            .map_or_else(
                || Ok(ReadCheck::Unchanged(Vec::new())),
                |target| target.check_read(entity),
            )
            .map_err(Into::into)
    }

    fn write(&mut self, view: &StoreView) -> Result<(), TaskFilesError> {
        self.target
            .as_ref()
            .map_or(Ok(()), |target| target.write(view, None))
            .map_err(Into::into)
    }

    fn contents(&self, view: &StoreView) -> Result<FilesByPath, TaskFilesError> {
        self.target
            .as_ref()
            .map_or_else(|| Ok(BTreeMap::new()), |_| format_contents(view))
            .map_err(Into::into)
    }

    fn find_edits(&self, tip: &FilesByPath) -> Result<Option<HandEdits>, TaskFilesError> {
        self.target
            .as_ref()
            .map(|target| target.find_edits(tip))
            .transpose()
            .map_err(Into::into)
    }

    fn after_import(
        &mut self,
        view: &StoreView,
        checked: Vec<CheckedFile>,
    ) -> Result<(), TaskFilesError> {
        if let Some(target) = &self.target {
            let mut update = WriteUpdate::default();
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
                                base: base.map(|base| FileBase {
                                    written: manifest_tips(&base.written),
                                    interrupted: base.interrupted.as_ref().map(manifest_tips),
                                }),
                                state: PinState::Held(Held {
                                    hash,
                                    reason: reason.diagnostic(),
                                }),
                            },
                        );
                    }
                }
            }
            target.write(view, Some(update))?;
        }
        Ok(())
    }
}

impl Target {
    fn check_read(&self, scope: Option<EntityId>) -> Result<ReadCheck, Error> {
        let Some(manifest) = self.manifest.load()? else {
            return Ok(if self.tasks_dir.exists() {
                ReadCheck::Changed
            } else {
                ReadCheck::Unchanged(Vec::new())
            });
        };
        let mut held = Vec::new();
        for path in recorded_paths(&manifest) {
            let entry = manifest.files.get(path);
            let pin = manifest.pinned.get(path);
            let entity = pin
                .map(|pin| pin.entity)
                .or_else(|| entry.map(|entry| entry.entity));
            if matches!((scope, entity), (Some(wanted), Some(actual)) if wanted != actual) {
                continue;
            }
            let file = self.tasks_dir.join(path);
            let current = current_hash(&file, entry, pin)?;
            match current {
                Some(hash) if known_hash(&manifest, path, hash) => {}
                Some(hash) => {
                    if let Some(pin) = pin
                        && let PinState::Held(saved) = &pin.state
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

    fn find_edits(&self, tip: &FilesByPath) -> Result<HandEdits, Error> {
        let manifest = self.manifest.load()?;
        let mut paths: BTreeSet<_> = tip.keys().collect();
        if let Some(manifest) = &manifest {
            paths.extend(recorded_paths(manifest));
        }
        let mut changed = Vec::new();
        for path in paths {
            let entry = manifest
                .as_ref()
                .and_then(|manifest| manifest.files.get(path));
            let pin = manifest
                .as_ref()
                .and_then(|manifest| manifest.pinned.get(path));
            let file = self.tasks_dir.join(path);
            let current = current_hash(&file, entry, pin)?;
            let Some(current) = current else { continue };
            if manifest
                .as_ref()
                .is_some_and(|manifest| known_hash(manifest, path, current))
            {
                continue;
            }
            if entry.is_none()
                && tip
                    .get(path)
                    .is_some_and(|content| Hash::of(&content.bytes) == current)
            {
                continue;
            }
            let Some(entity) = pin
                .map(|pin| pin.entity)
                .or_else(|| entry.map(|entry| entry.entity))
                .or_else(|| tip.get(path).map(|content| content.entity))
            else {
                continue;
            };
            let base = manifest
                .as_ref()
                .and_then(|manifest| file_base(manifest, path))
                .map(|base| EditBase {
                    written: store_tips(&base.written),
                    interrupted: base.interrupted.as_ref().map(store_tips),
                });
            match std::fs::read(&file) {
                Ok(bytes) => changed.push(EditedFile {
                    relative: path.clone(),
                    entity,
                    bytes,
                    base,
                }),
                Err(source) if source.kind() == ErrorKind::NotFound => {}
                Err(source) => {
                    return Err(trail_file_manifest::Error::Io { path: file, source }.into());
                }
            }
        }
        let recorded_tips = manifest
            .iter()
            .flat_map(|manifest| {
                [&manifest.tips]
                    .into_iter()
                    .chain(manifest.intent.iter().map(|intent| &intent.tips))
                    .chain(
                        manifest
                            .pinned
                            .values()
                            .filter_map(|pin| pin.base.as_ref())
                            .flat_map(|base| [&base.written].into_iter().chain(&base.interrupted)),
                    )
            })
            .map(store_tips)
            .collect();
        Ok(HandEdits {
            directory: self.tasks_dir.clone(),
            recorded_tips,
            changed,
        })
    }

    fn can_replace(
        &self,
        old: &Manifest,
        path: &str,
        accepted: &BTreeMap<String, Hash>,
        expected: Option<Hash>,
    ) -> Result<bool, Error> {
        let file = self.tasks_dir.join(path);
        let current = current_hash(&file, old.files.get(path), old.pinned.get(path))?;
        Ok(current.is_none_or(|hash| {
            known_hash(old, path, hash)
                || accepted.get(path) == Some(&hash)
                || expected == Some(hash)
        }))
    }

    /// Writes the contents that differ from the recorded files and removes the
    /// recorded files that are no longer needed. The intent goes into the manifest
    /// first and the final manifest last, so that a crash in between leaves a
    /// manifest that explains every file on disk.
    fn write(&self, view: &StoreView, update: Option<WriteUpdate>) -> Result<(), Error> {
        let contents = format_contents(view)?;
        let tips = manifest_tips(&view.tips);
        let previous = self.manifest.load()?;
        let first_write = previous.is_none();
        let old = previous.unwrap_or_else(empty_manifest);
        let WriteUpdate {
            accepted,
            mut pinned,
        } = update.unwrap_or_else(|| WriteUpdate {
            pinned: old.pinned.clone(),
            ..Default::default()
        });
        let protected: BTreeSet<_> = pinned.values().map(|pin| pin.entity).collect();
        let mut plan = self.plan(&contents, &old.files)?;
        plan.to_write.retain(|path, _| {
            !pinned.contains_key(path) && !protected.contains(&contents[path].entity)
        });
        plan.removed.retain(|path| !pinned.contains_key(*path));
        for path in pinned.keys() {
            keep_previous(&mut plan.kept, &old, path);
        }

        self.write_ignore_file()?;
        if !first_write
            && plan.to_write.is_empty()
            && plan.removed.is_empty()
            && tips == old.tips
            && old.pinned == pinned
            && old.intent.is_none()
        {
            return Ok(());
        }

        self.manifest.save(&Manifest {
            intent: Some(WriteIntent {
                tips: tips.clone(),
                files: plan.to_write.clone(),
            }),
            pinned: old
                .pinned
                .iter()
                .chain(&pinned)
                .map(|(path, pin)| (path.clone(), pin.clone()))
                .collect(),
            ..old.clone()
        })?;
        for path in plan.removed {
            if self.can_replace(&old, path, &accepted, None)? {
                self.remove(path)?;
            } else {
                keep_previous(&mut plan.kept, &old, path);
                pin_late(&mut pinned, &old, path, old.files[path].entity);
            }
        }
        let now_ns = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let mut files: BTreeMap<_, _> = plan
            .kept
            .into_iter()
            .map(|(path, entry)| (path, entry.refreshed(now_ns)))
            .collect();
        for (path, hash) in plan.to_write {
            let content = &contents[&path];
            if self.can_replace(&old, &path, &accepted, Some(hash))? {
                let file = self.tasks_dir.join(&path);
                trail_atomic_write::write(&file, &content.bytes)?;
                files.insert(
                    path,
                    FileEntry::of_file(content.entity, hash, &file, now_ns)?,
                );
            } else {
                keep_previous(&mut files, &old, &path);
                pin_late(&mut pinned, &old, &path, content.entity);
            }
        }
        self.manifest.save(&Manifest {
            tips,
            intent: None,
            files,
            pinned,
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
        contents: &FilesByPath,
        recorded: &'a BTreeMap<String, FileEntry>,
    ) -> Result<Plan<'a>, Error> {
        let mut kept = BTreeMap::new();
        let mut to_write = BTreeMap::new();
        for (path, content) in contents {
            let hash = Hash::of(&content.bytes);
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
            .filter(|path| !contents.contains_key(*path))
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

fn keep_previous(kept: &mut BTreeMap<String, FileEntry>, old: &Manifest, path: &str) {
    if let Some(entry) = old.files.get(path) {
        kept.insert(path.to_owned(), entry.clone());
    }
}

fn pin_late(
    pinned: &mut BTreeMap<String, Pinned>,
    old: &Manifest,
    path: &str,
    written_entity: EntityId,
) {
    let entity = old
        .pinned
        .get(path)
        .map(|pin| pin.entity)
        .or_else(|| old.files.get(path).map(|entry| entry.entity))
        .unwrap_or(written_entity);
    let base = file_base(old, path);
    pinned.insert(
        path.to_owned(),
        Pinned {
            entity,
            base,
            state: PinState::PendingCheck,
        },
    );
}

fn file_base(manifest: &Manifest, path: &str) -> Option<FileBase> {
    if let Some(pin) = manifest.pinned.get(path) {
        return pin.base.clone();
    }
    let intent = manifest
        .intent
        .as_ref()
        .filter(|intent| intent.files.contains_key(path));
    if manifest.files.contains_key(path) {
        let interrupted = intent
            .filter(|intent| intent.tips != manifest.tips)
            .map(|intent| intent.tips.clone());
        Some(FileBase {
            written: manifest.tips.clone(),
            interrupted,
        })
    } else {
        intent.map(|intent| FileBase {
            written: intent.tips.clone(),
            interrupted: None,
        })
    }
}

fn recorded_paths(manifest: &Manifest) -> BTreeSet<&String> {
    manifest
        .files
        .keys()
        .chain(manifest.pinned.keys())
        .chain(
            manifest
                .intent
                .iter()
                .flat_map(|intent| intent.files.keys()),
        )
        .collect()
}

fn known_hash(manifest: &Manifest, path: &str, hash: Hash) -> bool {
    manifest
        .files
        .get(path)
        .is_some_and(|entry| entry.hash == hash)
        || manifest
            .intent
            .as_ref()
            .and_then(|intent| intent.files.get(path))
            == Some(&hash)
}

fn current_hash(
    path: &std::path::Path,
    entry: Option<&FileEntry>,
    pin: Option<&Pinned>,
) -> Result<Option<Hash>, trail_file_manifest::Error> {
    match (entry, pin) {
        (Some(entry), None) => entry.current_hash(path),
        _ => Hash::of_file(path),
    }
}

fn store_tips(tips: &Tips) -> StoreTips {
    StoreTips {
        identities: tips.identities.clone(),
        tasks: tips.tasks.clone(),
        projects: tips.projects.clone(),
    }
}

fn manifest_tips(tips: &StoreTips) -> Tips {
    Tips {
        identities: tips.identities.clone(),
        tasks: tips.tasks.clone(),
        projects: tips.projects.clone(),
    }
}

#[derive(Default)]
struct WriteUpdate {
    accepted: BTreeMap<String, Hash>,
    pinned: BTreeMap<String, Pinned>,
}

/// Changes to apply: the recorded files that are still right, the contents
/// to write with the hash of their bytes, and the recorded paths to remove.
struct Plan<'a> {
    kept: BTreeMap<String, FileEntry>,
    to_write: BTreeMap<String, Hash>,
    removed: Vec<&'a String>,
}

fn empty_manifest() -> Manifest {
    Manifest {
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
