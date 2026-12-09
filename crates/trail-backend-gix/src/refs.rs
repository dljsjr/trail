use std::{ffi::OsStr, fs, io, os::unix::ffi::OsStrExt, thread, time::Duration};

use crate::Swap;
use gix::{
    lock::acquire::Fail,
    refs::{
        FullNameRef, Target,
        file::loose,
        transaction::{Change, LogChange, PreviousValue, RefEdit, RefLog},
    },
};
use trail_fsync::{Durability, Syncer};
use trail_layout::{DATA_REF, STORE_REF_PREFIX};
use trail_object_id::ObjectId;

use crate::{Error, object_id, raw};

fn full_name(name: &str) -> Result<&FullNameRef, Error> {
    name.try_into().map_err(|source| Error::ReadRef {
        name: name.to_owned(),
        source: Box::new(source),
    })
}

pub(crate) fn tip(repo: &gix::Repository, name: &str) -> Result<Option<ObjectId>, Error> {
    tip_of(repo, full_name(name)?)
}

fn tip_of(repo: &gix::Repository, name: &FullNameRef) -> Result<Option<ObjectId>, Error> {
    let path = repo.common_dir().join(OsStr::from_bytes(name.as_bstr()));
    match fs::read(path) {
        Ok(bytes) => {
            let reference =
                loose::Reference::try_from_path(name.to_owned(), &bytes, repo.object_hash())
                    .map_err(|source| read_error(name, source))?;
            return match reference.target {
                Target::Object(id) => object_id(id)
                    .map(Some)
                    .map_err(|source| read_error(name, source)),
                Target::Symbolic(_) => Err(Error::SymbolicRef(name.as_bstr().to_string())),
            };
        }
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::IsADirectory
            ) => {}
        Err(err) => return Err(read_error(name, err)),
    }
    let Some(packed) = repo
        .refs
        .open_packed_buffer()
        .map_err(|source| read_error(name, source))?
    else {
        return Ok(None);
    };
    let reference = packed
        .try_find(name.as_bstr())
        .map_err(|source| read_error(name, source))?;
    reference
        .map(|reference| object_id(reference.target()).map_err(|source| read_error(name, source)))
        .transpose()
}

pub(crate) fn swap(
    repo: &gix::Repository,
    expected: Option<ObjectId>,
    new: ObjectId,
    syncer: &Syncer<'_>,
) -> Result<Swap, Error> {
    const LAST_ATTEMPT: usize = 20;
    let full_name = full_name(DATA_REF)?;
    let edit = RefEdit {
        name: full_name.to_owned(),
        deref: false,
        change: Change::Update {
            log: LogChange {
                mode: RefLog::AndReference,
                force_create_reflog: false,
                message: "trail".into(),
            },
            expected: expected.map_or(PreviousValue::MustNotExist, |id| {
                PreviousValue::MustExistAndMatch(Target::Object(raw(id)))
            }),
            new: Target::Object(raw(new)),
        },
    };
    let common = repo.common_dir();
    let path = common.join(DATA_REF);
    let directory = common.join(STORE_REF_PREFIX.trim_end_matches('/'));
    let lock_path = path.with_added_extension("lock");
    let mut attempt = 0;
    loop {
        attempt += 1;
        let mut new_parents = Vec::new();
        if syncer.durability() == Durability::On {
            for (dir, parent) in directory.ancestors().zip(directory.ancestors().skip(1)) {
                if dir == common
                    || dir
                        .try_exists()
                        .map_err(|source| read_error(full_name, source))?
                {
                    break;
                }
                new_parents.push(parent);
            }
        }
        match repo
            .refs
            .transaction()
            .prepare([edit.clone()], Fail::Immediately, Fail::Immediately)
        {
            Ok(prepared) => {
                // The packed-refs snapshot used by prepare may predate a git pack-refs.
                let actual = tip_of(repo, full_name)?;
                if actual != expected {
                    return Ok(Swap::Stale { actual });
                }
                if actual == Some(new) {
                    // gix discards the ref lock file when the target does not change.
                    return Ok(Swap::Moved);
                }
                syncer.flush(&lock_path)?;
                syncer
                    .rename(&path, || prepared.commit(None))
                    .map_err(Error::MoveRef)?;
                // gix may create the ref's directory while preparing the update.
                for parent in new_parents {
                    syncer.write_out_directory(parent)?;
                }
                syncer.flush(&directory)?;
                return Ok(Swap::Moved);
            }
            Err(source) => {
                // gix also reports a missing expected tip as a failed CAS constraint.
                let mismatch =
                    source.is_conflict() || (expected.is_some() && source.is_not_found());
                if mismatch {
                    let actual = tip_of(repo, full_name)?;
                    if actual != expected {
                        return Ok(Swap::Stale { actual });
                    }
                }
                if attempt == LAST_ATTEMPT || !(mismatch || source.is_retryable()) {
                    return Err(Error::MoveRef(source));
                }
                if mismatch
                    && let Err(source) = repo.refs.force_refresh_packed_buffer()
                    && !source.is_not_found()
                {
                    return Err(Error::MoveRef(source));
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

fn read_error(name: &FullNameRef, source: impl std::error::Error + Send + Sync + 'static) -> Error {
    Error::ReadRef {
        name: name.as_bstr().to_string(),
        source: Box::new(source),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trail_testkit::Fixture;

    #[test]
    fn retries_when_gix_cannot_see_the_ref_git_just_packed() {
        let fixture = Fixture::new();
        let path = fixture.git_repo("repo");
        let mut repo = gix::open(&path).unwrap();
        repo.refs.write_reflog = gix::refs::store::WriteReflog::Disable;
        let name = DATA_REF;
        let expected = object_id(repo.head_id().unwrap().detach()).unwrap();
        fixture.git(&path, &["pack-refs", "--all"]);
        let file = repo.refs.packed_refs_path();
        let original_time = fs::metadata(&file).unwrap().modified().unwrap();
        let packed = repo.refs.cached_packed_buffer().unwrap().unwrap();
        assert!(packed.try_find(name).unwrap().is_none());

        fixture.git(&path, &["update-ref", name, "HEAD"]);
        fixture.git(&path, &["pack-refs", "--all"]);
        fs::File::open(file)
            .unwrap()
            .set_modified(original_time)
            .unwrap();
        let packed = repo.refs.cached_packed_buffer().unwrap().unwrap();
        assert!(packed.try_find(name).unwrap().is_none());
        assert_eq!(tip(&repo, name).unwrap(), Some(expected));

        fixture.git(&path, &["commit", "--allow-empty", "-m", "Next commit"]);
        let new = object_id(repo.head_id().unwrap().detach()).unwrap();
        assert_eq!(
            swap(
                &repo,
                Some(expected),
                new,
                &Syncer::new(trail_fsync::Durability::On)
            )
            .unwrap(),
            Swap::Moved
        );
        assert_eq!(tip(&repo, name).unwrap(), Some(new));
    }
}
