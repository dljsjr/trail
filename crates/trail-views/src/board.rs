use std::{cell::Cell, fmt::Display};

use trail_cache::{Cache, Warning};
use trail_object_id::ObjectId;
use trail_schema::Schema;
use trail_store::{Head, Locked, Store};

use crate::Error;

/// One checked view of a pinned tip.
pub struct PinnedBoard<'store> {
    head: Head<'store>,
    cache: Cache<'store>,
}

impl<'store> PinnedBoard<'store> {
    /// The query must only read and return data; nothing may be printed or
    /// changed before a doubtful result has had its one retry.
    pub fn read<T>(
        store: &Store,
        schema: &Schema,
        waiting: impl Fn(&dyn Display),
        warn: impl Fn(&Warning),
        mut query: impl FnMut(&PinnedBoard<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let head = store.head()?;
        let mut cached = Cache::open(&head, schema).map(|cache| PinnedBoard { head, cache });
        let mut lock = None;
        let warn = warn_once(warn);
        retry_on_doubt(
            |rebuild| {
                if let Some(board) = cached.take() {
                    return query(&board);
                }
                let lock = match &mut lock {
                    Some(lock) => lock,
                    empty => empty.insert(store.lock(&waiting)?),
                };
                query(&PinnedBoard::locked(lock, schema, &warn, rebuild)?)
            },
            |error| matches!(error, Error::CacheDoubt(_)),
        )
    }

    pub fn tip(&self) -> ObjectId {
        self.head.tip()
    }

    pub fn locked(
        lock: &Locked<'store>,
        schema: &'store Schema,
        warn: impl FnOnce(&Warning),
        rebuild: bool,
    ) -> Result<Self, Error> {
        let (head, cache) = if rebuild {
            Cache::rebuild(lock, schema, warn)?
        } else {
            Cache::refresh(lock, schema, [], warn)?
        };
        Ok(Self { head, cache })
    }
}

/// Give a doubtful attempt one retry on a full rebuild.
pub fn retry_on_doubt<T, E>(
    mut query: impl FnMut(bool) -> Result<T, E>,
    is_doubt: impl FnOnce(&E) -> bool,
) -> Result<T, E> {
    match query(false) {
        Err(error) if is_doubt(&error) => query(true),
        result => result,
    }
}

pub fn warn_once<W: ?Sized>(warn: impl Fn(&W)) -> impl Fn(&W) {
    let warned = Cell::new(false);
    move |warning| {
        if !warned.replace(true) {
            warn(warning);
        }
    }
}

mod citations;
mod list;
mod lookup;
mod parents;
mod staged;
mod sync_divergence;
mod views;
pub use list::{Scanned, sort_oldest_first};
pub use lookup::IdentityRows;
pub use parents::ParentCycle;
pub use staged::StagedBoard;
pub use sync_divergence::newly_divergent;

#[cfg(test)]
mod tests;
