//! Project keys, task references, and display labels.

use trail_id::EntityId;

mod display;
mod prefix;
mod project;
mod reference;

pub use display::{
    DisplayKeys, ResolveError, TaskKeyEntry, TaskKeyRow, TaskQuery, key_with, resolve_with,
};

pub use project::{InvalidProjectKey, ProjectKey};
pub use reference::{InvalidTaskRef, TaskRef};

pub const MIN_KEY_LENGTH: usize = 4;

/// An item's display label, or its full ID when it has no label.
pub fn label_or_id(id: EntityId, label: Option<String>) -> String {
    label.unwrap_or_else(|| id.to_string())
}
