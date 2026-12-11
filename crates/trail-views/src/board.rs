use std::{cell::Cell, fmt::Display};

use trail_cache::{Cache, Warning};
use trail_object_id::ObjectId;
use trail_schema::Schema;
use trail_store::{Head, Locked, Store};

use crate::Error;

/// One checked view of a pinned tip.
pub struct PinnedBoard<'store, 'schema> {
    head: Head<'store>,
    cache: Cache<'schema>,
}

impl PinnedBoard<'_, '_> {
    /// The query must only read and return data; nothing may be printed or
    /// changed before a doubtful result has had its one retry.
    pub fn read<T>(
        store: &Store,
        schema: &Schema,
        waiting: impl Fn(&dyn Display),
        warn: impl Fn(&Warning),
        mut query: impl FnMut(&PinnedBoard<'_, '_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let head = store.head()?;
        let doubtful = if let Some(cache) = Cache::open(&head, schema) {
            match query(&PinnedBoard { head, cache }) {
                Err(Error::CacheDoubt(_)) => true,
                result => return result,
            }
        } else {
            false
        };
        let lock = store.lock(waiting)?;
        let warned = Cell::new(false);
        let warn_once = |warning: &Warning| {
            if !warned.replace(true) {
                warn(warning);
            }
        };
        if !doubtful {
            let board = PinnedBoard::locked(&lock, schema, warn_once)?;
            match query(&board) {
                Err(Error::CacheDoubt(_)) => (),
                result => return result,
            }
        }
        query(&PinnedBoard::rebuild_locked(&lock, schema, warn_once)?)
    }

    pub fn tip(&self) -> ObjectId {
        self.head.tip()
    }

    pub fn tree(&self) -> ObjectId {
        self.cache.tree()
    }
}

impl<'store, 'schema> PinnedBoard<'store, 'schema> {
    pub fn locked(
        lock: &Locked<'store>,
        schema: &'schema Schema,
        warn: impl FnOnce(&Warning),
    ) -> Result<Self, Error> {
        let (head, cache) = Cache::refresh(lock, schema, [], warn)?;
        Ok(Self { head, cache })
    }

    pub fn rebuild_locked(
        lock: &Locked<'store>,
        schema: &'schema Schema,
        warn: impl FnOnce(&Warning),
    ) -> Result<Self, Error> {
        let (head, cache) = Cache::rebuild(lock, schema, warn)?;
        Ok(Self { head, cache })
    }
}

mod list;
mod lookup;
mod views;
pub use list::sort_oldest_first;
pub use lookup::IdentityRows;

#[cfg(test)]
mod tests;
