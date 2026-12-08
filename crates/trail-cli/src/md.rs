use std::{path::Path, rc::Rc, sync::Arc};

use trail_commands::Diagnostics;
use trail_keys::TaskRef;
use trail_schema::Schema;

use crate::{error::Error, run::Output};

#[derive(Debug, clap::Subcommand)]
pub enum Command {
    /// Print one task as Markdown
    Show {
        /// The task key (APP-9dv4) or ID
        task: TaskRef,
    },
}

pub fn run(
    directory: &Path,
    diagnostics: Rc<dyn Diagnostics>,
    schema: Arc<Schema>,
    command: Command,
) -> Result<Output, Error> {
    let checked = trail_repository::open(directory)?;
    let session = trail_commands_git::open(checked, (), diagnostics, schema)?;
    match command {
        Command::Show { task } => Ok(Output::Raw(session.md_show(&task)?)),
    }
}
