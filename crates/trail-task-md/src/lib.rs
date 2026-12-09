//! Read and write Markdown for a Trail task.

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
pub use model::{ParsedFile, Placement, ProjectReference, TaskReference};
pub use parse::parse_task;
pub use write::{ConflictBlock, TaskFile};
