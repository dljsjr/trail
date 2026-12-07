mod index;

use std::{error::Error as StdError, path::Path};

use trail_entity::Task;
use trail_keys::{DisplayKeys, TaskRef};
use trail_list_index::Index;
use trail_object_id::ObjectId;
use trail_op::EntityType;
use trail_schema::Schema;
use trail_store::{Head, Store};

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
    if let Some(dir) = cache_dir.as_deref()
        && let Some(view) = cached_view(&head, dir, schema, reference, &warn)?
    {
        return Ok(ShownTask { tip, view });
    }

    let snapshot = head.snapshot()?;
    let state = State::read_snapshot(&snapshot, schema)?;
    let id = DisplayKeys::new(&state.key_entries()?).resolve_task(reference)?;
    let view = state
        .view(schema)?
        .tasks
        .into_iter()
        .find(|task| task.id == id)
        .ok_or(Error::Unnamed(id))?;
    if let Some(dir) = cache_dir {
        let saved = index::build(&state, schema)
            .write(&dir, tree)
            .and_then(|()| {
                if let Some(log_id) = snapshot.log_id(EntityType::Task, id)
                    && let Some(read) = state.task(id)
                {
                    trail_state_record::write(&dir, log_id, trail_projection::project(&read.log))?;
                }
                Ok(())
            });
        if let Err(warning) = saved {
            warn(&warning);
        }
    }
    Ok(ShownTask { tip, view })
}

fn cached_view(
    head: &Head<'_>,
    dir: &Path,
    schema: &Schema,
    reference: &TaskRef,
    warn: impl Fn(&(dyn StdError + 'static)),
) -> Result<Option<TaskView>, Error> {
    let Some(index) = Index::read(dir, head.tree()) else {
        return Ok(None);
    };
    let Some(lookup) = index::Lookup::new(&index, schema) else {
        return Ok(None);
    };
    let Some(entries) = lookup.key_entries() else {
        return Ok(None);
    };
    head.check_root_layout()?;
    let display = DisplayKeys::new(&entries);
    let id = display.resolve_task(reference)?;
    let location = head
        .log_location(EntityType::Task, id)?
        .ok_or(Error::MissingIndexedTask(id))?;
    let log_id = location.object_id();
    if let Some(projection) = trail_state_record::read(dir, id, EntityType::Task, log_id)
        && let Ok(task) = Task::from_projection(schema, projection)
    {
        return lookup.view(schema, &display, &task).map(Some);
    }

    let read = read_stored(schema, location.read()?, trail_entity::task, |kind, id| {
        lookup.contains(kind, id)
    })?;
    let view = lookup.view(schema, &display, &read.entity)?;
    if let Err(warning) =
        trail_state_record::write(dir, log_id, trail_projection::project(&read.log))
    {
        warn(&warning);
    }
    Ok(Some(view))
}
