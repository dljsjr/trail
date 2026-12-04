//! The Markdown format of task and project files in a
//! working tree (storage spec 13.2 to 13.5, 13.7).

mod block;
mod error;
mod frontmatter;
mod lines;
mod model;
mod parse;
mod scalar;
mod write;
mod yaml;

pub use block::{BlockPart, BlockValue, ParsedBlock};
pub use error::{Error, ValueError};
pub use model::{ParsedFile, ParsedKind, Placement, ProjectReference, TaskReference};
pub use parse::{parse_project, parse_task};
pub use write::{ConflictBlock, ProjectFile, TaskFile};
