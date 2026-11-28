use std::{fs, io, thread, time::Duration};

use gix::{
    ObjectId,
    lock::acquire::Fail,
    refs::{
        Target,
        file::loose,
        transaction::{Change, LogChange, PreviousValue, RefEdit, RefLog},
    },
};
use trail_backend::Swap;
use trail_layout::StoreRef;

use crate::Error;

pub(crate) fn tip(repo: &gix::Repository, name: StoreRef) -> Result<Option<ObjectId>, Error> {
    let path = repo.common_dir().join(name.as_str());
    match fs::read(path) {
        Ok(bytes) => {
            let full_name: &gix::refs::FullNameRef = name.as_str().try_into().unwrap();
            let reference =
                loose::Reference::try_from_path(full_name.to_owned(), &bytes, repo.object_hash())
                    .map_err(|source| read_error(name, source))?;
            return match reference.target {
                Target::Object(id) => Ok(Some(id)),
                Target::Symbolic(_) => Err(Error::SymbolicRef(name)),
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
        .try_find(name.as_str())
        .map_err(|source| read_error(name, source))?;
    Ok(reference.map(|reference| reference.target()))
}

pub(crate) fn swap(
    repo: &gix::Repository,
    name: StoreRef,
    expected: Option<ObjectId>,
    new: ObjectId,
) -> Result<Swap<ObjectId>, Error> {
    const LAST_ATTEMPT: usize = 20;
    let full_name: &gix::refs::FullNameRef = name.as_str().try_into().unwrap();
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
                PreviousValue::MustExistAndMatch(Target::Object(id))
            }),
            new: Target::Object(new),
        },
    };
    let move_error = |source| Error::MoveRef { name, source };
    for attempt in 1.. {
        match repo
            .refs
            .transaction()
            .prepare([edit.clone()], Fail::Immediately, Fail::Immediately)
        {
            Ok(prepared) => {
                // The packed-refs snapshot used by prepare may predate a git pack-refs.
                let actual = tip(repo, name)?;
                if actual != expected {
                    return Ok(Swap::Stale { actual });
                }
                prepared.commit(None).map_err(move_error)?;
                return Ok(Swap::Moved);
            }
            Err(source) => {
                if source.is_conflict() || source.is_not_found() {
                    let actual = tip(repo, name)?;
                    if actual != expected {
                        return Ok(Swap::Stale { actual });
                    }
                }
                if attempt == LAST_ATTEMPT || !(source.is_conflict() || source.is_retryable()) {
                    return Err(move_error(source));
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
    }
    unreachable!()
}

fn read_error(name: StoreRef, source: impl std::error::Error + Send + Sync + 'static) -> Error {
    Error::ReadRef {
        name,
        source: Box::new(source),
    }
}
