//! Read and write Markdown for a Trail task.

mod block;
mod body;
mod error;
mod frontmatter;
mod lines;
mod model;
mod parse;
mod scalar;
mod write;
mod yaml;

pub use block::BlockValues;
pub use body::written_body;
pub use error::{Error, ValueError};
pub use model::{Body, FieldLine, ParentReference, ParsedFile, ParsedLocation, ProjectReference};
pub use parse::parse_task;
pub use write::{Markdown, SpelledId, TaskFile, WrittenLocation, WrittenParent, WrittenValue};
