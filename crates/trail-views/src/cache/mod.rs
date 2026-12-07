mod index;
mod refresh;

use std::{collections::BTreeMap, error::Error as StdError, path::Path};

use trail_entity::{Read, Task};
use trail_id::EntityId;
use trail_keys::{DisplayKeys, TaskRef};
use trail_list_index::Index;
use trail_object_id::ObjectId;
use trail_op::EntityType;
use trail_projection::Projection;
use trail_schema::Schema;
use trail_store::{Head, Store};

use crate::{Error, State, TaskView, state::read_stored};

pub struct ShownTask {
    pub tip: ObjectId,
    pub view: TaskView,
}

/// Validated state and the head that it was read from.
pub struct PinnedState<'a> {
    head: Head<'a>,
    state: State,
}

impl<'a> PinnedState<'a> {
    pub fn read(head: Head<'a>, schema: &Schema) -> Result<Self, Error> {
        let state = State::read_snapshot(&head.snapshot()?, schema)?;
        Ok(Self { head, state })
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// Saves only the lookup index, not per-task records.
    pub fn save_lookup_index(&self, schema: &Schema, warn: impl Fn(&(dyn StdError + 'static))) {
        if let Some(dir) = self.head.cache_dir() {
            try_write_lookup_index(&self.state, schema, &dir, self.head.tree(), &warn);
        }
    }
}

fn try_write_lookup_index(
    state: &State,
    schema: &Schema,
    dir: &Path,
    tree: ObjectId,
    warn: &impl Fn(&(dyn StdError + 'static)),
) -> bool {
    if let Err(warning) = index::build(state, schema).write(dir, tree) {
        warn(&warning);
        return false;
    }
    true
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
    if let Some(dir) = cache_dir
        && try_write_lookup_index(&state, schema, &dir, tree, &warn)
        && let Some(log_id) = snapshot.log_id(EntityType::Task, id)
        && let Some(read) = state.task(id)
        && let Err(warning) =
            trail_state_record::write(&dir, log_id, trail_projection::project(&read.log))
    {
        warn(&warning);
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
    let Some((base, mut index)) = Index::read(dir) else {
        return Ok(None);
    };
    let refresh = base != head.tree();
    let mut tasks = if refresh {
        let Some(tasks) = refresh::index(head, base, schema, &mut index) else {
            return Ok(None);
        };
        tasks
    } else {
        BTreeMap::new()
    };
    let Some(candidate) = prepare_cached_view(head, dir, schema, reference, &index, &mut tasks)?
    else {
        return Ok(None);
    };
    let saved = if refresh {
        index.write(dir, head.tree())
    } else {
        Ok(())
    };
    if let Err(warning) = saved.and_then(|()| {
        if let Some((log, projection)) = candidate.record {
            trail_state_record::write(dir, log, projection)?;
        }
        Ok(())
    }) {
        warn(&warning);
    }
    Ok(Some(candidate.view))
}

struct CachedTask {
    view: TaskView,
    record: Option<(ObjectId, Projection)>,
}

fn prepare_cached_view(
    head: &Head<'_>,
    dir: &Path,
    schema: &Schema,
    reference: &TaskRef,
    index: &Index,
    changed: &mut BTreeMap<EntityId, Read<Task>>,
) -> Result<Option<CachedTask>, Error> {
    let Some(lookup) = index::Lookup::new(index, schema) else {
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
    let read = if let Some(read) = changed.remove(&id) {
        read
    } else {
        if let Some(projection) = trail_state_record::read(dir, id, EntityType::Task, log_id)
            && let Ok(task) = Task::from_projection(schema, projection)
        {
            return Ok(Some(CachedTask {
                view: lookup.view(schema, &display, &task)?,
                record: None,
            }));
        }
        read_stored(schema, location.read()?, trail_entity::task, |kind, id| {
            index::contains(index, kind, id)
        })?
    };
    Ok(Some(CachedTask {
        view: lookup.view(schema, &display, &read.entity)?,
        record: Some((log_id, trail_projection::project(&read.log))),
    }))
}
