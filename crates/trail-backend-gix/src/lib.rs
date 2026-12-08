#[cfg(test)]
#[allow(clippy::unreachable)]
mod durability_tests;
#[cfg(test)]
mod history_tests;
mod read_back;
mod records;
mod refs;

pub use records::{BLOB_MODE, Commit, CommitMeta, Entry, Swap, TREE_MODE};

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashSet, VecDeque},
    fmt::Display,
    fs, io,
    path::PathBuf,
};

use gix::objs::{CommitRefIter, Kind, Write, WriteTo, commit::ref_iter::Token};
use trail_fsync::{Durability, Syncer};
use trail_layout::{DATA_REF, RemoteName, TRACKING_ROOT};
use trail_object_id::ObjectId;
use trail_recovery::{Recover, Recovery};
use trail_repository::Checked;

pub struct Git {
    repo: gix::Repository,
    state_dir: PathBuf,
    durability: Durability,
    #[cfg(test)]
    observe: Option<Observer>,
}

pub struct Guard {
    _lock: trail_lock::Guard,
    /// The objects written under this lock that no read-back has confirmed.
    written: RefCell<BTreeMap<ObjectId, Written>>,
}

struct Written {
    kind: Kind,
    bytes: Vec<u8>,
    synced: bool,
}

#[cfg(test)]
type Observer = Box<dyn Fn(trail_fsync::Event<'_>)>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Couldn't open the Git repository: {path}")]
    Open {
        path: PathBuf,
        #[source]
        source: gix::Error,
    },
    #[error("Couldn't create the lock file's directory: {path}")]
    LockDirectory {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error(transparent)]
    Lock(#[from] trail_lock::Error),
    #[error(transparent)]
    Durability(#[from] trail_fsync::Error),
    #[error("Couldn't read the Git refs under `refs/trail-remotes/`")]
    TrackingRefs(#[source] gix::Error),
    #[error("Couldn't read Git ref `{}`", .name.escape_debug())]
    ReadRef {
        name: String,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("Trail data is damaged: Git ref `{}` points to another ref instead of a commit", .0.escape_debug())]
    SymbolicRef(String),
    #[error("Couldn't update Git ref `{DATA_REF}`")]
    MoveRef(#[source] gix::Error),
    #[error("Couldn't open the Git object store: {path}")]
    ObjectStore {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("Couldn't look up Git object {id}")]
    FindObject {
        id: ObjectId,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("Couldn't read Git {kind} {id}")]
    ReadObject {
        kind: Kind,
        id: ObjectId,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("Trail data is damaged: couldn't read Git {kind} {id} after saving your change")]
    ReadBack {
        kind: Kind,
        id: ObjectId,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("Couldn't write a Git {kind}")]
    WriteObject {
        kind: Kind,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("Can't write a Git tree entry with mode {0:o}")]
    Mode(u16),
    #[error("Couldn't compare the histories of Git commits {one} and {two}")]
    MergeBase {
        one: ObjectId,
        two: ObjectId,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::Mode(_) => Some(Recovery::Bug),
            Self::Open { .. }
            | Self::LockDirectory { .. }
            | Self::Lock(_)
            | Self::Durability(_)
            | Self::TrackingRefs(_)
            | Self::ReadRef { .. }
            | Self::SymbolicRef(_)
            | Self::MoveRef(_)
            | Self::ObjectStore { .. }
            | Self::FindObject { .. }
            | Self::ReadObject { .. }
            | Self::ReadBack { .. }
            | Self::WriteObject { .. }
            | Self::MergeBase { .. } => None,
        }
    }
}

impl Git {
    pub fn open(checked: &Checked, durability: Durability) -> Result<Self, Error> {
        let path = checked.git_dir();
        let mut repo = gix::open::Options::default()
            .open_path_as_is(true)
            .open(path)
            .map_err(|source| Error::Open {
                path: path.to_owned(),
                source,
            })?;
        repo.refs.write_reflog = gix::refs::store::WriteReflog::Disable;
        Ok(Self {
            repo,
            state_dir: checked.common_dir().join("trail"),
            durability,
            #[cfg(test)]
            observe: None,
        })
    }

    /// Opens Git objects without configured replacements, so IDs name their own bytes.
    pub fn open_immutable(checked: &Checked) -> Result<Self, Error> {
        let mut git = Self::open(checked, Durability::default())?;
        git.repo.objects.ignore_replacements = true;
        Ok(git)
    }

    pub fn state_dir(&self) -> &std::path::Path {
        &self.state_dir
    }

    /// Replacement objects can return different bytes for the same ID.
    pub fn has_replacements(&self) -> bool {
        !self.repo.objects.ignore_replacements
            && self
                .repo
                .objects
                .store_ref()
                .replacements()
                .next()
                .is_some()
    }

    /// Reads history with a temporary cache for objects shared by nearby commits.
    pub fn with_cached_history<T>(&self, read: impl FnOnce(&Self) -> T) -> T {
        if self.has_replacements() {
            return read(self);
        }
        let mut repo = self.repo.clone();
        repo.object_cache_size(32 * 1024 * 1024);
        read(&Self {
            repo,
            state_dir: self.state_dir.clone(),
            durability: self.durability,
            #[cfg(test)]
            observe: None,
        })
    }

    fn syncer(&self) -> Syncer<'_> {
        let syncer = Syncer::new(self.durability);
        #[cfg(test)]
        if let Some(observe) = self.observe.as_deref() {
            return syncer.with_observer(observe);
        }
        syncer
    }

    fn write(&self, guard: &Guard, kind: Kind, bytes: &[u8]) -> Result<ObjectId, Error> {
        let mut hasher = gix::hash::hasher(gix::hash::Kind::Sha1);
        hasher.update(&gix::objs::encode::loose_header(kind, bytes.len() as u64));
        hasher.update(bytes);
        let id = hasher
            .try_finalize()
            .map_err(|source| write_error(kind, source))?;
        let id = object_id(id).map_err(|source| write_error(kind, source))?;
        self.write_known(kind, bytes, id)?;
        guard.written.borrow_mut().insert(
            id,
            Written {
                kind,
                bytes: bytes.to_vec(),
                synced: false,
            },
        );
        Ok(id)
    }

    fn write_known(&self, kind: Kind, bytes: &[u8], id: ObjectId) -> Result<(), Error> {
        self.repo
            .objects
            .write_buf_with_known_id(kind, bytes, raw(id))
            .map_err(|source| write_error(kind, source))?;
        Ok(())
    }

    fn encode_and_write(&self, guard: &Guard, value: impl WriteTo) -> Result<ObjectId, Error> {
        let kind = value.kind();
        let mut bytes = Vec::new();
        value
            .write_to(&mut bytes)
            .map_err(|source| write_error(kind, source))?;
        self.write(guard, kind, &bytes)
    }

    fn sync_objects(&self, guard: &Guard, syncer: &Syncer<'_>) -> Result<(), Error> {
        let mut written = guard.written.borrow_mut();
        let unsynced: Vec<_> = written
            .iter_mut()
            .filter(|(_, object)| !object.synced)
            .collect();
        if unsynced.is_empty() {
            return Ok(());
        }
        let objects = self.repo.objects.store_ref().path();
        let mut directories = BTreeSet::new();
        for (id, object) in unsynced {
            let hex = id.to_string();
            let directory = objects.join(&hex[..2]);
            syncer.write_out_file(&directory.join(&hex[2..]))?;
            object.synced = true;
            directories.insert(directory);
        }
        for directory in directories {
            syncer.write_out_directory(&directory)?;
        }
        syncer.write_out_directory(objects)?;
        Ok(())
    }
}

impl Git {
    pub fn lock(&self, waiting: impl FnOnce(&dyn Display)) -> Result<Guard, Error> {
        fs::create_dir_all(&self.state_dir).map_err(|source| Error::LockDirectory {
            path: self.state_dir.clone(),
            source,
        })?;
        let lock = trail_lock::Lock::default()
            .acquire(&self.state_dir.join("lock"), |event| waiting(&event))?;
        Ok(Guard {
            _lock: lock,
            written: RefCell::default(),
        })
    }

    pub fn tracking_refs(&self) -> Result<Vec<String>, Error> {
        let refs = self.repo.references().map_err(Error::TrackingRefs)?;
        refs.prefixed(TRACKING_ROOT.as_bytes())
            .map_err(Error::TrackingRefs)?
            .map(|reference| {
                reference
                    .map(|reference| reference.name().as_bstr().to_string())
                    .map_err(Error::TrackingRefs)
            })
            .collect()
    }

    pub fn tracking_tip(&self, remote: &RemoteName) -> Result<Option<ObjectId>, Error> {
        refs::tip(&self.repo, &remote.tracking_ref())
    }

    pub fn tip(&self) -> Result<Option<ObjectId>, Error> {
        refs::tip(&self.repo, DATA_REF)
    }

    /// Whether the repository holds a Git object of this ID. An error means
    /// that gix couldn't tell. Not every such failure is one: gix answers
    /// "no" where a pack index is damaged or unreadable, or where a directory
    /// of loose objects can't be searched.
    pub fn has_object(&self, id: ObjectId) -> Result<bool, Error> {
        // `has_object` of gix answers from a file's presence, and says "no"
        // when it fails to search.
        let header = self
            .repo
            .try_find_header(raw(id))
            .map_err(|source| Error::FindObject {
                id,
                source: Box::new(source),
            })?;
        Ok(header.is_some())
    }

    pub fn commit(&self, id: ObjectId) -> Result<Commit, Error> {
        let commit = self
            .repo
            .find_commit(raw(id))
            .map_err(|source| read_error(Kind::Commit, id, source))?;
        decode_commit(&commit.data).map_err(|source| Error::ReadObject {
            kind: Kind::Commit,
            id,
            source,
        })
    }

    /// The committer time of an immutable commit, in Unix seconds.
    pub fn commit_time(&self, id: ObjectId) -> Result<i64, Error> {
        let commit = self
            .repo
            .find_commit(raw(id))
            .map_err(|source| read_error(Kind::Commit, id, source))?;
        commit
            .time()
            .map(|time| time.seconds)
            .map_err(|source| read_error(Kind::Commit, id, source))
    }

    pub fn tree(&self, id: ObjectId) -> Result<Vec<Entry>, Error> {
        let tree = self
            .repo
            .find_tree(raw(id))
            .map_err(|source| read_error(Kind::Tree, id, source))?;
        tree.iter()
            .map(|entry| {
                let entry = entry.map_err(|source| read_error(Kind::Tree, id, source))?;
                Ok(Entry {
                    name: entry.filename().to_vec(),
                    mode: entry.mode().value(),
                    id: object_id(entry.object_id())
                        .map_err(|source| read_error(Kind::Tree, id, source))?,
                })
            })
            .collect()
    }

    pub fn blob(&self, id: ObjectId) -> Result<Vec<u8>, Error> {
        let mut blob = self
            .repo
            .find_blob(raw(id))
            .map_err(|source| read_error(Kind::Blob, id, source))?;
        Ok(std::mem::take(&mut blob.data))
    }

    pub fn write_blob(&self, guard: &Guard, bytes: &[u8]) -> Result<ObjectId, Error> {
        self.write(guard, Kind::Blob, bytes)
    }

    pub fn write_tree(&self, guard: &Guard, entries: Vec<Entry>) -> Result<ObjectId, Error> {
        let mut entries = entries
            .into_iter()
            .map(|entry| {
                Ok(gix::objs::tree::Entry {
                    mode: gix::objs::tree::EntryMode::try_from(u32::from(entry.mode))
                        .map_err(|_| Error::Mode(entry.mode))?,
                    filename: entry.name.into(),
                    oid: raw(entry.id),
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        entries.sort();
        self.encode_and_write(guard, gix::objs::Tree { entries })
    }

    pub fn write_commit(
        &self,
        guard: &Guard,
        value: Commit,
        meta: &CommitMeta<'_>,
    ) -> Result<ObjectId, Error> {
        let signature = gix::actor::Signature {
            name: meta.name.into(),
            email: meta.email.into(),
            time: gix::date::Time {
                seconds: meta.seconds,
                offset: 0,
            },
        };
        self.encode_and_write(
            guard,
            gix::objs::Commit {
                tree: raw(value.tree),
                parents: value.parents.into_iter().map(raw).collect(),
                author: signature.clone(),
                committer: signature,
                encoding: None,
                message: meta.message.into(),
                extra_headers: Vec::new(),
            },
        )
    }

    pub fn compare_and_swap(
        &self,
        guard: &Guard,
        expected: Option<ObjectId>,
        new: ObjectId,
    ) -> Result<Swap, Error> {
        let syncer = self.syncer();
        self.sync_objects(guard, &syncer)?;
        refs::swap(&self.repo, expected, new, &syncer)
    }

    pub fn gc_pid(&self) -> PathBuf {
        self.repo.common_dir().join("gc.pid")
    }

    pub fn read_back(&self, guard: &Guard, commit: ObjectId) -> Result<(), Error> {
        read_back::read_back(self, guard, commit)
    }

    /// The best common ancestor of two commits, or `None` if their histories
    /// share none. The walk stops where it finds it.
    pub fn merge_base(&self, one: ObjectId, two: ObjectId) -> Result<Option<ObjectId>, Error> {
        let failed = |source| Error::MergeBase { one, two, source };
        let mut graph = gix::revwalk::Graph::new(&self.repo.objects, None);
        gix_revision::merge_base(raw(one), &[raw(two)], &mut graph)
            .map_err(|source| failed(source.into()))?
            .map(|bases| object_id(*bases.first()).map_err(|source| failed(Box::new(source))))
            .transpose()
    }

    /// Whether `descendant` is `ancestor`, or reaches it through parents.
    pub fn is_ancestor(&self, ancestor: ObjectId, descendant: ObjectId) -> Result<bool, Error> {
        let mut seen = HashSet::from([descendant]);
        // Nearest first: the ancestor that is asked about is usually close.
        let mut pending = VecDeque::from([descendant]);
        while let Some(id) = pending.pop_front() {
            if id == ancestor {
                return Ok(true);
            }
            let parents = self.commit(id)?.parents;
            pending.extend(parents.into_iter().filter(|&parent| seen.insert(parent)));
        }
        Ok(false)
    }
}

fn raw(id: ObjectId) -> gix::ObjectId {
    id.into_bytes().into()
}

#[derive(Debug, thiserror::Error)]
#[error("The Git object ID isn't SHA-1: {0}")]
struct UnsupportedObjectId(gix::ObjectId);

fn object_id(id: gix::ObjectId) -> Result<ObjectId, UnsupportedObjectId> {
    match id {
        gix::ObjectId::Sha1(bytes) => Ok(bytes.into()),
        _ => Err(UnsupportedObjectId(id)),
    }
}

/// The tree and parents of a commit. Nothing after them is read.
fn decode_commit(data: &[u8]) -> Result<Commit, Box<dyn std::error::Error + Send + Sync>> {
    let mut tokens = CommitRefIter::from_bytes(data, gix::hash::Kind::Sha1);
    let tree = tokens.tree_id()?;
    let mut parents = Vec::new();
    // `parent_ids` would end the list quietly at a line that it can't parse.
    for token in tokens {
        let Token::Parent { id } = token? else {
            break;
        };
        parents.push(object_id(id)?);
    }
    Ok(Commit {
        tree: object_id(tree)?,
        parents,
    })
}

fn read_error(
    kind: Kind,
    id: ObjectId,
    source: impl std::error::Error + Send + Sync + 'static,
) -> Error {
    Error::ReadObject {
        kind,
        id,
        source: Box::new(source),
    }
}

fn write_error(kind: Kind, source: impl std::error::Error + Send + Sync + 'static) -> Error {
    Error::WriteObject {
        kind,
        source: Box::new(source),
    }
}
