//! Task and project pages: the Markdown files that a store renders into a
//! working tree (storage spec 13.2 to 13.5, 13.7).

mod block;
mod error;
mod lines;
mod model;
mod parse;
mod render;
mod scalar;

pub use block::{
    BlockContent, BlockLabel, BlockPart, BlockValue, NoteLabel, PagePlacement, ParsedBlock,
};
pub use error::{Error, ValueError};
pub use model::{Entry, Frontmatter, Page};
pub use parse::parse;
pub use render::{ConflictBlock, ProjectPage, TaskPage};
