//! The Markdown format of task and project files in a
//! working tree (storage spec 13.2 to 13.5, 13.7).

mod block;
mod error;
mod lines;
mod model;
mod parse;
mod scalar;
mod write;

pub use block::{
    BlockContent, BlockLabel, BlockPart, BlockValue, FilePlacement, NoteLabel, ParsedBlock,
};
pub use error::{Error, ValueError};
pub use model::{Entry, Frontmatter, ParsedFile};
pub use parse::parse;
pub use write::{ConflictBlock, ProjectFile, TaskFile};
