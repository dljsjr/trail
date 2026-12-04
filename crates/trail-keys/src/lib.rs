//! Project keys and task references (storage spec 2.5–2.7).

mod display;
mod prefix;
mod project;
mod reference;

pub use display::{DisplayKeys, ResolveError, TaskKeyEntry};

pub use prefix::unique_prefixes;
pub use project::{InvalidProjectKey, ProjectKey};
pub use reference::{InvalidTaskRef, TaskRef};

pub const MIN_KEY_LENGTH: usize = 4;
