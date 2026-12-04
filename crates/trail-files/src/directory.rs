use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use trail_commands::{
    CheckedFile, EditedFile, FileBase, FileContents, FileRefusal, FilesByPath, HandEdits,
    ReadCheck, RejectedEdit, StoreView, TaskFiles, TaskFilesError,
};
use trail_discover::Location;
use trail_file_manifest::{FileEntry, Hash, Manifest, ManifestFile, TaskPath, WriteIntent};
use trail_id::EntityId;
use trail_layout::Tips;

use crate::Error;
use crate::format::format_contents;

/// Git and jj ignore every file in the directory, this file included.
const IGNORE_FILE: &[u8] = b"*\n";

/// Where copies of files that Trail couldn't import go.
const REJECTED: &str = ".rejected";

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
                || Ok(ReadCheck::Unchanged),
                |target| target.check_read(entity),
            )
            .map_err(Into::into)
    }

    fn write(
        &mut self,
        view: &StoreView,
        checked: Vec<CheckedFile>,
    ) -> Result<Vec<RejectedEdit>, TaskFilesError> {
        self.target
            .as_ref()
            .map_or(Ok(Vec::new()), |target| target.write(view, checked))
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

    fn discard_manifest(&mut self) -> Result<(), TaskFilesError> {
        self.target
            .as_ref()
            .map_or(Ok(()), |target| target.manifest.remove())
            .map_err(Into::into)
    }
}

impl Target {
    fn check_read(&self, scope: Option<EntityId>) -> Result<ReadCheck, Error> {
        let Some(manifest) = self.manifest.load()? else {
            return Ok(if self.tasks_dir.exists() {
                ReadCheck::Changed
            } else {
                ReadCheck::Unchanged
            });
        };
        for path in recorded_paths(&manifest) {
            let entry = manifest.files.get(path);
            if matches!((scope, entry), (Some(wanted), Some(entry)) if wanted != entry.entity) {
                continue;
            }
            let current = current_hash(&self.locate(path)?, entry)?;
            if current.is_some_and(|hash| !known_hash(&manifest, path, hash)) {
                return Ok(ReadCheck::Changed);
            }
        }
        Ok(ReadCheck::Unchanged)
    }

    fn find_edits(&self, tip: &FilesByPath) -> Result<HandEdits, Error> {
        let manifest = self.manifest.load()?;
        let mut paths: BTreeSet<_> = tip.keys().map(String::as_str).collect();
        if let Some(manifest) = &manifest {
            paths.extend(recorded_paths(manifest));
        }
        let mut changed = Vec::new();
        for path in paths {
            let entry = manifest
                .as_ref()
                .and_then(|manifest| manifest.files.get(path));
            let file = self.locate(path)?;
            if let Some(entry) = entry
                && entry.matches_stat(&file)?
            {
                continue;
            }
            let Some(bytes) = read(&file)? else {
                continue;
            };
            let current = Hash::of(&bytes);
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
            let Some(entity) = entry
                .map(|entry| entry.entity)
                .or_else(|| tip.get(path).map(|content| content.entity))
            else {
                continue;
            };
            let base = manifest
                .as_ref()
                .and_then(|manifest| file_base(manifest, path));
            changed.push(EditedFile {
                relative: path.to_owned(),
                entity,
                bytes,
                base,
            });
        }
        let recorded_tips = manifest
            .iter()
            .flat_map(|manifest| {
                [&manifest.tips]
                    .into_iter()
                    .chain(manifest.intent.iter().map(|intent| &intent.tips))
            })
            .copied()
            .collect();
        Ok(HandEdits {
            directory: self.tasks_dir.clone(),
            recorded_tips,
            changed,
        })
    }

    /// Writes the contents that differ from the recorded files and removes the
    /// recorded files that are no longer needed. The intent goes into the manifest
    /// first and the final manifest last, so that a crash in between leaves a
    /// manifest that explains every file on disk.
    fn write(
        &self,
        view: &StoreView,
        checked: Vec<CheckedFile>,
    ) -> Result<Vec<RejectedEdit>, Error> {
        let contents = format_contents(view)?;
        let tips = view.tips;
        let previous = self.manifest.load()?;
        let first_write = previous.is_none();
        let old = previous.unwrap_or_else(empty_manifest);
        let mut rejected = Vec::new();
        let mut examined = BTreeMap::new();
        for CheckedFile { file, refusal } in checked {
            if let Some(reason) = refusal {
                rejected.push(self.set_aside(&file.relative, &file.bytes, reason)?);
            }
            examined.insert(file.relative, Hash::of(&file.bytes));
        }
        let checked: BTreeMap<&str, Hash> = examined
            .iter()
            .map(|(path, &hash)| (path.as_str(), hash))
            .collect();
        let plan = self.plan(&contents, &old.files, &checked)?;

        self.write_ignore_file()?;
        if !first_write
            && plan.to_write.is_empty()
            && plan.removed.is_empty()
            && tips == old.tips
            && old.intent.is_none()
        {
            return Ok(rejected);
        }

        self.manifest.save(&Manifest {
            intent: Some(WriteIntent {
                tips,
                files: plan
                    .to_write
                    .iter()
                    .map(|(path, &(hash, _))| (path.clone(), hash))
                    .collect(),
            }),
            ..old.clone()
        })?;
        for path in plan.removed {
            let examined = checked.get(path).copied();
            rejected.extend(self.save_unexplained(&old, path, [examined, None])?);
            self.remove(path)?;
        }
        let now_ns = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let mut files: BTreeMap<_, _> = plan
            .kept
            .into_iter()
            .map(|(path, entry)| (path, entry.refreshed(now_ns)))
            .collect();
        for (path, (hash, content)) in plan.to_write {
            let examined = checked.get(path.as_str()).copied();
            rejected.extend(self.save_unexplained(&old, path.as_str(), [examined, Some(hash)])?);
            let file = self.locate(path.as_str())?;
            trail_atomic_write::write(&file, &content.bytes)?;
            files.insert(
                path,
                FileEntry::of_file(content.entity, hash, &file, now_ns)?,
            );
        }
        self.manifest.save(&Manifest {
            tips,
            intent: None,
            files,
        })?;
        Ok(rejected)
    }

    /// Saves the file at `path` aside if the write would destroy bytes that
    /// Trail didn't write and nothing else accounts for: they changed after
    /// the scan.
    fn save_unexplained(
        &self,
        old: &Manifest,
        path: &str,
        accounted: [Option<Hash>; 2],
    ) -> Result<Option<RejectedEdit>, Error> {
        let Some(bytes) = read(&self.locate(path)?)? else {
            return Ok(None);
        };
        let current = Hash::of(&bytes);
        if known_hash(old, path, current) || accounted.contains(&Some(current)) {
            return Ok(None);
        }
        self.set_aside(path, &bytes, FileRefusal::LateEdit)
            .map(Some)
    }

    /// Saves `bytes` of the file at `path` under a new name in the directory of
    /// rejected files.
    fn set_aside(
        &self,
        path: &str,
        bytes: &[u8],
        reason: FileRefusal,
    ) -> Result<RejectedEdit, Error> {
        let name = path.rsplit_once('/').map_or(path, |(_, name)| name);
        let stem = name.strip_suffix(".md").unwrap_or(name);
        let now_ns = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        Ok(RejectedEdit {
            path: self.locate(path)?,
            saved: save_new(&self.locate(REJECTED)?, stem, now_ns, bytes)?,
            reason,
        })
    }

    /// The file at `path` below the task directory, which is not reached
    /// through a symbolic link: one could lead outside the directory.
    fn locate(&self, path: &str) -> Result<PathBuf, Error> {
        let mut file = self.tasks_dir.clone();
        for component in path.split('/') {
            file.push(component);
            match std::fs::symlink_metadata(&file) {
                Ok(metadata) if metadata.is_symlink() => return Err(Error::Link(file)),
                Err(source) if source.kind() != ErrorKind::NotFound => {
                    return Err(trail_file_manifest::Error::Io { path: file, source }.into());
                }
                _ => {}
            }
        }
        Ok(file)
    }

    fn write_ignore_file(&self) -> Result<(), Error> {
        let file = self.locate(".gitignore")?;
        if Hash::of_file(&file)? != Some(Hash::of(IGNORE_FILE)) {
            trail_atomic_write::write(&file, IGNORE_FILE)?;
        }
        Ok(())
    }

    fn plan<'a>(
        &self,
        contents: &'a FilesByPath,
        recorded: &'a BTreeMap<TaskPath, FileEntry>,
        checked: &BTreeMap<&'a str, Hash>,
    ) -> Result<Plan<'a>, Error> {
        let mut kept = BTreeMap::new();
        let mut to_write = BTreeMap::new();
        for (path, content) in contents {
            let hash = Hash::of(&content.bytes);
            let file = self.locate(path)?;
            let task_path: TaskPath = path.parse()?;
            // A file whose content stays and that was edited after the scan
            // keeps its entry, so the next scan imports the edit.
            let keeps = match recorded.get(path.as_str()) {
                Some(entry) if entry.hash == hash => entry
                    .current_hash(&file)?
                    .filter(|&current| {
                        current == hash || checked.get(path.as_str()) != Some(&current)
                    })
                    .map(|_| entry),
                _ => None,
            };
            match keeps {
                Some(entry) => {
                    kept.insert(task_path, entry.clone());
                }
                None => {
                    to_write.insert(task_path, (hash, content));
                }
            }
        }
        let removed = recorded
            .keys()
            .map(TaskPath::as_str)
            .chain(checked.keys().copied())
            .filter(|path| !contents.contains_key(*path))
            .collect();
        Ok(Plan {
            kept,
            to_write,
            removed,
        })
    }

    fn remove(&self, path: &str) -> Result<(), Error> {
        let file = self.locate(path)?;
        match std::fs::remove_file(&file) {
            Err(source) if source.kind() != ErrorKind::NotFound => {
                Err(Error::Remove { path: file, source })
            }
            _ => Ok(()),
        }
    }
}

/// Writes `bytes` to a new file `<stem>.<time>.md` in `directory`. If that name
/// is taken, the next time that is free is used.
fn save_new(directory: &Path, stem: &str, time: u128, bytes: &[u8]) -> Result<PathBuf, Error> {
    let save = |saved: &Path| {
        std::fs::create_dir_all(directory)?;
        let mut file = match std::fs::File::create_new(saved) {
            Err(source) if source.kind() == ErrorKind::AlreadyExists => return Ok(false),
            file => file?,
        };
        file.write_all(bytes)?;
        Ok(true)
    };
    let mut time = time;
    loop {
        let saved = directory.join(format!("{stem}.{time}.md"));
        match save(&saved) {
            Ok(true) => return Ok(saved),
            Ok(false) => time += 1,
            Err(source) => {
                return Err(Error::SetAside {
                    path: saved,
                    source,
                });
            }
        }
    }
}

fn file_base(manifest: &Manifest, path: &str) -> Option<FileBase> {
    let intent = manifest
        .intent
        .as_ref()
        .filter(|intent| intent.files.contains_key(path));
    if manifest.files.contains_key(path) {
        let interrupted = intent
            .filter(|intent| intent.tips != manifest.tips)
            .map(|intent| intent.tips);
        Some(FileBase {
            written: manifest.tips,
            interrupted,
        })
    } else {
        intent.map(|intent| FileBase {
            written: intent.tips,
            interrupted: None,
        })
    }
}

fn recorded_paths(manifest: &Manifest) -> BTreeSet<&str> {
    manifest
        .files
        .keys()
        .chain(
            manifest
                .intent
                .iter()
                .flat_map(|intent| intent.files.keys()),
        )
        .map(TaskPath::as_str)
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
    path: &Path,
    entry: Option<&FileEntry>,
) -> Result<Option<Hash>, trail_file_manifest::Error> {
    match entry {
        Some(entry) => entry.current_hash(path),
        None => Hash::of_file(path),
    }
}

/// The bytes of the file at `path`, or `None` if there is no file.
fn read(path: &Path) -> Result<Option<Vec<u8>>, trail_file_manifest::Error> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(source) if source.kind() == ErrorKind::NotFound => Ok(None),
        Err(source) => Err(trail_file_manifest::Error::Io {
            path: path.to_owned(),
            source,
        }),
    }
}

/// Changes to apply: the recorded files that are still right, the contents
/// to write with the hash of their bytes, and the paths to remove.
struct Plan<'a> {
    kept: BTreeMap<TaskPath, FileEntry>,
    to_write: BTreeMap<TaskPath, (Hash, &'a FileContents)>,
    removed: BTreeSet<&'a str>,
}

fn empty_manifest() -> Manifest {
    Manifest {
        tips: Tips::default(),
        intent: None,
        files: BTreeMap::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_saved_at_the_same_time_get_different_names() {
        let directory = tempfile::tempdir().unwrap();

        let first = save_new(directory.path(), "PROJECT", 7, b"first").unwrap();
        let second = save_new(directory.path(), "PROJECT", 7, b"second").unwrap();

        assert_eq!(first, directory.path().join("PROJECT.7.md"));
        assert_eq!(second, directory.path().join("PROJECT.8.md"));
        assert_eq!(std::fs::read(first).unwrap(), b"first");
        assert_eq!(std::fs::read(second).unwrap(), b"second");
    }
}
