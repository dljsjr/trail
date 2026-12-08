use trail_id::EntityId;
use trail_keys::TaskRef;
use trail_schema::Schema;
use trail_views::State;

use crate::{
    Error, IdentityConfig, Session,
    task::{resolve_task, take_task},
};

impl<C: IdentityConfig, R> Session<C, R> {
    pub fn md_show(&self, task: &TaskRef) -> Result<String, Error> {
        let state = State::read(&self.store, &self.schema)?;
        let id = resolve_task(&state, task)?;
        render(&state, &self.schema, id)
    }
}

fn render(state: &State, schema: &Schema, id: EntityId) -> Result<String, Error> {
    let view = take_task(state.view(schema)?, id)?;
    trail_views::task_file(&view)
        .write()
        .map_err(|source| Error::WriteMarkdown { task: id, source })
}
