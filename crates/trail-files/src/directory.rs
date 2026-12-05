use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use trail_commands::{
    CheckedFile, EditedFile, FileContents, FileRefusal, FilesByPath, HandEdits, ImportTaskFiles,
    ReadCheck, RejectedEdit, TaskFiles, TaskFilesError,
};
use trail_file_manifest::{FileEntry, Hash, Intended, Manifest, ManifestFile, TaskPath};
use trail_id::EntityId;
use trail_object_id::ObjectId;
use trail_repository::Checked;
use trail_views::StoreView;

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

#[derive(Clone, Copy)]
enum WriteMode {
    Refresh,
    Import,
}

impl WriteMode {
    fn write_file(self, path: &Path, bytes: &[u8]) -> Result<(), Error> {
        match self {
            Self::Refresh => trail_atomic_write::write(path, bytes)?,
            Self::Import => trail_atomic_write::create(path, bytes)?,
        }
        Ok(())
    }
}

impl TaskDirectory {
    pub fn for_working_tree(repository: &Checked) -> Self {
        TaskDirectory {
            target: repository.work_tree().map(|work_tree| Target {
                tasks_dir: work_tree.join(".trail/tasks"),
                manifest: ManifestFile::for_working_tree(repository.common_dir(), work_tree),
            }),
        }
    }

    /// The path that prevents a first materialization, if there is one.
    pub fn import_obstacle(&self) -> Result<Option<PathBuf>, Error> {
        self.target
            .as_ref()
            .map_or(Ok(None), Target::import_obstacle)
    }

    /// Materializes an import without replacing files at its destination.
    pub fn write_import(&self, view: &StoreView) -> Result<(), Error> {
        if let Some(path) = self.import_obstacle()? {
            return Err(Error::OccupiedImport(path));
        }
        if let Some(target) = &self.target {
            target.write(view, Vec::new(), WriteMode::Import)?;
        }
        Ok(())
    }
}

impl ImportTaskFiles for TaskDirectory {
    fn import_obstacle(&self) -> Result<Option<PathBuf>, TaskFilesError> {
        TaskDirectory::import_obstacle(self).map_err(Into::into)
    }

    fn write_import(&self, view: &StoreView) -> Result<(), TaskFilesError> {
        TaskDirectory::write_import(self, view).map_err(Into::into)
    }
}

impl TaskFiles for TaskDirectory {
    fn check_unchanged(
        &mut self,
        scope: Option<&BTreeSet<EntityId>>,
    ) -> Result<ReadCheck, TaskFilesError> {
        self.target
            .as_ref()
            .map_or_else(
                || Ok(ReadCheck::Unchanged),
                |target| target.check_read(scope),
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
            .map_or(Ok(Vec::new()), |target| {
                target.write(view, checked, WriteMode::Refresh)
            })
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
    fn import_obstacle(&self) -> Result<Option<PathBuf>, Error> {
        let directory = &self.tasks_dir;
        let io = |path: &Path, source| trail_file_manifest::Error::Io {
            path: path.to_owned(),
            source,
        };
        for path in directory.parent().into_iter().chain([directory.as_path()]) {
            match std::fs::symlink_metadata(path) {
                Ok(metadata) if metadata.is_dir() => {}
                Ok(_) => return Ok(Some(path.to_owned())),
                Err(source) if source.kind() == ErrorKind::NotFound => return Ok(None),
                Err(source) => return Err(io(path, source).into()),
            }
        }
        let first = directory
            .read_dir()
            .and_then(|mut entries| entries.next().transpose())
            .map_err(|source| io(directory, source))?;
        Ok(first.map(|_| directory.clone()))
    }

    fn check_read(&self, scope: Option<&BTreeSet<EntityId>>) -> Result<ReadCheck, Error> {
        let Some(manifest) = self.manifest.load()? else {
            return Ok(if self.tasks_dir.exists() {
                ReadCheck::Changed
            } else {
                ReadCheck::Unchanged
            });
        };
        for path in recorded_paths(&manifest) {
            if let Some(scope) = scope
                && let Some(id) = owner(&manifest, path)
                && !scope.contains(&id)
            {
                continue;
            }
            let current = current_hash(&self.locate(path)?, manifest.files.get(path))?;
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
            let Some(entity) = manifest
                .as_ref()
                .and_then(|manifest| owner(manifest, path))
                .or_else(|| tip.get(path).map(|content| content.entity))
            else {
                continue;
            };
            // What a file of an interrupted write showed before it was edited
            // isn't known, unless the write never reached it.
            let base = manifest
                .as_ref()
                .filter(|manifest| {
                    manifest.files.contains_key(path) && !manifest.intended.contains_key(path)
                })
                .map(|manifest| manifest.tip);
            changed.push(EditedFile {
                relative: path.to_owned(),
                entity,
                bytes,
                base,
            });
        }
        Ok(HandEdits {
            directory: self.tasks_dir.clone(),
            recorded_tip: manifest.map(|manifest| manifest.tip),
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
        mode: WriteMode,
    ) -> Result<Vec<RejectedEdit>, Error> {
        let contents = format_contents(view)?;
        let tip = view.tip;
        let previous = match mode {
            WriteMode::Refresh => self.manifest.load()?,
            WriteMode::Import => None,
        };
        let first_write = previous.is_none();
        let old = previous.unwrap_or_else(|| empty_manifest(tip));
        let mut rejected = Vec::new();
        let mut examined = BTreeMap::new();
        let mut owners = BTreeMap::new();
        for CheckedFile { file, refusal } in checked {
            if let Some(reason) = refusal {
                let current = self.file_of(&contents, file.entity)?;
                rejected.push(self.set_aside(&file.relative, &file.bytes, reason, current)?);
            }
            examined.insert(file.relative.clone(), Hash::of(&file.bytes));
            owners.insert(file.relative, file.entity);
        }
        let checked: BTreeMap<&str, Hash> = examined
            .iter()
            .map(|(path, &hash)| (path.as_str(), hash))
            .collect();
        let plan = self.plan(&contents, &old, &checked)?;

        self.write_ignore_file(mode)?;
        if !first_write
            && plan.to_write.is_empty()
            && plan.removed.is_empty()
            && tip == old.tip
            && old.intended.is_empty()
        {
            return Ok(rejected);
        }

        // What an earlier interrupted write left stays attributable until this
        // write has replaced or removed it.
        let mut intended = old.intended.clone();
        intended.extend(plan.to_write.iter().map(|(path, &(hash, content))| {
            let entity = content.entity;
            (path.clone(), Intended { entity, hash })
        }));
        self.manifest.save(&Manifest {
            intended,
            ..old.clone()
        })?;
        for path in plan.removed {
            let examined = checked.get(path).copied();
            let current = match owner(&old, path).or_else(|| owners.get(path).copied()) {
                Some(entity) => self.file_of(&contents, entity)?,
                None => None,
            };
            rejected.extend(self.save_unexplained(&old, path, [examined, None], current)?);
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
            let file = self.locate(path.as_str())?;
            if matches!(mode, WriteMode::Refresh) {
                let accounted = [examined, Some(hash)];
                let current = Some(file.clone());
                rejected.extend(self.save_unexplained(&old, path.as_str(), accounted, current)?);
            }
            mode.write_file(&file, &content.bytes)?;
            files.insert(
                path,
                FileEntry::of_file(content.entity, hash, &file, now_ns)?,
            );
        }
        self.manifest.save(&Manifest {
            tip,
            intended: BTreeMap::new(),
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
        current: Option<PathBuf>,
    ) -> Result<Option<RejectedEdit>, Error> {
        let Some(bytes) = read(&self.locate(path)?)? else {
            return Ok(None);
        };
        let hash = Hash::of(&bytes);
        if known_hash(old, path, hash) || accounted.contains(&Some(hash)) {
            return Ok(None);
        }
        self.set_aside(path, &bytes, FileRefusal::LateEdit, current)
            .map(Some)
    }

    /// Saves `bytes` of the file at `path` under a new name in the directory of
    /// rejected files.
    fn set_aside(
        &self,
        path: &str,
        bytes: &[u8],
        reason: FileRefusal,
        current: Option<PathBuf>,
    ) -> Result<RejectedEdit, Error> {
        let name = path.rsplit_once('/').map_or(path, |(_, name)| name);
        let stem = name.strip_suffix(".md").unwrap_or(name);
        let now_ns = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        Ok(RejectedEdit {
            path: self.locate(path)?,
            saved: save_new(&self.locate(REJECTED)?, stem, now_ns, bytes)?,
            reason,
            current,
        })
    }

    /// The file that `contents` has for `entity`, if it has one.
    fn file_of(&self, contents: &FilesByPath, entity: EntityId) -> Result<Option<PathBuf>, Error> {
        contents
            .iter()
            .find(|(_, file)| file.entity == entity)
            .map(|(path, _)| self.locate(path))
            .transpose()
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

    fn write_ignore_file(&self, mode: WriteMode) -> Result<(), Error> {
        let file = self.locate(".gitignore")?;
        if Hash::of_file(&file)? != Some(Hash::of(IGNORE_FILE)) {
            mode.write_file(&file, IGNORE_FILE)?;
        }
        Ok(())
    }

    fn plan<'a>(
        &self,
        contents: &'a FilesByPath,
        old: &'a Manifest,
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
            let keeps = match old.files.get(path.as_str()) {
                Some(entry) if entry.hash == hash => entry
                    .current_hash(&file)?
                    .filter(|&current| {
                        current == hash
                            || (checked.get(path.as_str()) != Some(&current)
                                && !known_hash(old, path, current))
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
        let removed = recorded_paths(old)
            .into_iter()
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

fn recorded_paths(manifest: &Manifest) -> BTreeSet<&str> {
    manifest
        .files
        .keys()
        .chain(manifest.intended.keys())
        .map(TaskPath::as_str)
        .collect()
}

/// The task or project whose file Trail wrote, or was writing, at `path`.
fn owner(manifest: &Manifest, path: &str) -> Option<EntityId> {
    manifest
        .files
        .get(path)
        .map(|entry| entry.entity)
        .or_else(|| manifest.intended.get(path).map(|intended| intended.entity))
}

/// Whether Trail wrote a file with this hash at `path`.
fn known_hash(manifest: &Manifest, path: &str, hash: Hash) -> bool {
    manifest
        .files
        .get(path)
        .is_some_and(|entry| entry.hash == hash)
        || manifest
            .intended
            .get(path)
            .is_some_and(|intended| intended.hash == hash)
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

fn empty_manifest(tip: ObjectId) -> Manifest {
    Manifest {
        tip,
        intended: BTreeMap::new(),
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
