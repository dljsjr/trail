//! Project keys and task references (storage spec 2.5–2.7).

mod board;
mod project;

pub use board::{BoardKeys, ResolveError, TaskKeyEntry};

pub use project::{InvalidProjectKey, ProjectKey};
