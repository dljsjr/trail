use std::{fs, io, thread, time::Duration};

use gix::{
    lock::acquire::Fail,
    refs::{
        FullNameRef, Target,
        file::loose,
        transaction::{Change, LogChange, PreviousValue, RefEdit, RefLog},
    },
};
use trail_backend::Swap;
use trail_fsync::Syncer;
use trail_layout::StoreRef;
use trail_object_id::ObjectId;

use crate::{Error, object_id, raw};

pub(crate) fn tip(repo: &gix::Repository, name: &FullNameRef) -> Result<Option<ObjectId>, Error> {
    let relative =
        gix::path::from_byte_slice(name.as_bstr()).map_err(|source| read_error(name, source))?;
    let path = repo.common_dir().join(relative);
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
    name: StoreRef,
    expected: Option<ObjectId>,
    new: ObjectId,
    syncer: &Syncer<'_>,
) -> Result<Swap<ObjectId>, Error> {
    const LAST_ATTEMPT: usize = 20;
    let full_name: &FullNameRef = name.as_str().try_into().unwrap();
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
    let path = common.join(name.as_str());
    let directory = path.parent().expect("store refs have a parent directory");
    let lock_path = path.with_added_extension("lock");
    let move_error = |source| Error::MoveRef { name, source };
    for attempt in 1.. {
        let mut new_parents = Vec::new();
        for dir in directory.ancestors().take_while(|dir| *dir != common) {
            if dir
                .try_exists()
                .map_err(|source| read_error(full_name, source))?
            {
                break;
            }
            new_parents.push(
                dir.parent()
                    .expect("a ref directory is below the common directory"),
            );
        }
        match repo
            .refs
            .transaction()
            .prepare([edit.clone()], Fail::Immediately, Fail::Immediately)
        {
            Ok(prepared) => {
                // The packed-refs snapshot used by prepare may predate a git pack-refs.
                let actual = tip(repo, full_name)?;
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
                    .map_err(move_error)?;
                // gix may create the ref's directory while preparing the update.
                for parent in new_parents {
                    syncer.write_out_directory(parent)?;
                }
                syncer.flush(directory)?;
                return Ok(Swap::Moved);
            }
            Err(source) => {
                // gix also reports a missing expected tip as a failed CAS constraint.
                let mismatch =
                    source.is_conflict() || (expected.is_some() && source.is_not_found());
                if mismatch {
                    let actual = tip(repo, full_name)?;
                    if actual != expected {
                        return Ok(Swap::Stale { actual });
                    }
                }
                if attempt == LAST_ATTEMPT || !(mismatch || source.is_retryable()) {
                    return Err(move_error(source));
                }
                if mismatch
                    && let Err(source) = repo.refs.force_refresh_packed_buffer()
                    && !source.is_not_found()
                {
                    return Err(move_error(source));
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
    }
    unreachable!()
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
    use trail_op::EntityType;
    use trail_testkit::Fixture;

    #[test]
    fn retries_when_gix_cannot_see_the_ref_git_just_packed() {
        let fixture = Fixture::new();
        let path = fixture.git_repo("repo");
        let mut repo = gix::open(&path).unwrap();
        repo.refs.write_reflog = gix::refs::store::WriteReflog::Disable;
        let name = StoreRef::Entity(EntityType::Task);
        let expected = object_id(repo.head_id().unwrap().detach()).unwrap();
        fixture.git(&path, &["pack-refs", "--all"]);
        let file = repo.refs.packed_refs_path();
        let original_time = fs::metadata(&file).unwrap().modified().unwrap();
        let packed = repo.refs.cached_packed_buffer().unwrap().unwrap();
        assert!(packed.try_find(name.as_str()).unwrap().is_none());

        fixture.git(&path, &["update-ref", name.as_str(), "HEAD"]);
        fixture.git(&path, &["pack-refs", "--all"]);
        fs::File::open(file)
            .unwrap()
            .set_modified(original_time)
            .unwrap();
        let packed = repo.refs.cached_packed_buffer().unwrap().unwrap();
        assert!(packed.try_find(name.as_str()).unwrap().is_none());
        let full_name = name.as_str().try_into().unwrap();
        assert_eq!(tip(&repo, full_name).unwrap(), Some(expected));

        fixture.git(&path, &["commit", "--allow-empty", "-m", "Next commit"]);
        let new = object_id(repo.head_id().unwrap().detach()).unwrap();
        assert_eq!(
            swap(
                &repo,
                name,
                Some(expected),
                new,
                &Syncer::new(trail_fsync::Durability::On)
            )
            .unwrap(),
            Swap::Moved
        );
        assert_eq!(tip(&repo, full_name).unwrap(), Some(new));
    }
}
