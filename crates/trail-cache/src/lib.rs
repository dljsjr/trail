//! The local cache of checked Trail data.

mod cache;
mod codec;
mod edges;
mod files;
mod legacy;
mod row;

pub use cache::{Cache, Doubt, Error, IdPrefix, InvalidIdPrefix, Warning, WriteAccess};
pub use edges::EdgeKind;
pub use row::{ProjectRow, Projected, Row, RowData, TaskRow};
