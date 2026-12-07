mod index;

use std::error::Error as StdError;

use trail_keys::{DisplayKeys, TaskRef};
use trail_list_index::Index;
use trail_object_id::ObjectId;
use trail_op::EntityType;
use trail_schema::Schema;
use trail_store::Store;

use crate::{Error, State, TaskView, state::read_stored};

pub struct ShownTask {
    pub tip: ObjectId,
    pub view: TaskView,
}

pub fn show(
    store: &Store,
    schema: &Schema,
    reference: &TaskRef,
    warn: impl Fn(&(dyn StdError + 'static)),
) -> Result<ShownTask, Error> {
    let head = store.head()?;
    let tip = head.tip();
    let tree = head.tree();
    let cache_dir = head.cache_dir();
    if let Some(index) = cache_dir.as_deref().and_then(|dir| Index::read(dir, tree))
        && let Some(lookup) = index::Lookup::new(&index, schema)
        && let Some(entries) = lookup.key_entries()
    {
        head.check_root_layout()?;
        let display = DisplayKeys::new(&entries);
        let id = display.resolve_task(reference)?;
        if let Some(log) = head.log(EntityType::Task, id)? {
            let read = read_stored(schema, log, trail_entity::task, |kind, id| {
                lookup.contains(kind, id)
            })?;
            if let Ok(view) = lookup.view(schema, &display, &read.entity) {
                return Ok(ShownTask { tip, view });
            }
        }
    }

    let state = State::read_snapshot(&head.snapshot()?, schema)?;
    let id = DisplayKeys::new(&state.key_entries()?).resolve_task(reference)?;
    let view = state
        .view(schema)?
        .tasks
        .into_iter()
        .find(|task| task.id == id)
        .ok_or(Error::Unnamed(id))?;
    if let Some(dir) = cache_dir
        && let Err(warning) = index::build(&state, schema).write(&dir, tree)
    {
        warn(&warning);
    }
    Ok(ShownTask { tip, view })
}
