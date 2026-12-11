use trail_id::EntityId;
use trail_keys::TaskRef;
use trail_rules::Destination;
use trail_task_md::{
    ParentReference, ParsedLocation, ProjectReference, SpelledId, WrittenLocation, WrittenParent,
};

use crate::{EditRefusal, same_block};

pub(crate) fn compare<E: From<EditRefusal>>(
    edited: &ParsedLocation,
    written: [&WrittenLocation; 2],
    resolve_task: impl Fn(&TaskRef) -> Result<EntityId, E>,
    resolve_project: impl Fn(&ProjectReference) -> Result<EntityId, E>,
) -> Result<Option<Destination>, E> {
    let (project, parent) = match edited {
        ParsedLocation::Lines { project, parent } => (project.as_ref(), parent.as_ref()),
        ParsedLocation::Block(draft) => {
            if let WrittenLocation::Block(base) = written[0]
                && same_block(draft, base, same_side)
            {
                return Ok(None);
            }
            return Err(EditRefusal::ConflictBlock.into());
        }
    };
    let old_projects = written.map(|location| match location {
        WrittenLocation::Lines { project, .. } => project.as_ref(),
        WrittenLocation::Block(_) => None,
    });
    let old_parents = written.map(|location| match location {
        WrittenLocation::Lines { parent, .. } => parent.as_ref(),
        WrittenLocation::Block(_) => None,
    });
    let project = project
        .map(|project| {
            original_spelling(project.as_str(), old_projects)
                .map_or_else(|| resolve_project(project), Ok)
        })
        .transpose()?;
    let destination = if let Some(parent) = parent {
        if !old_projects
            .into_iter()
            .any(|old| old.map(|id| id.id) == project)
        {
            return Err(EditRefusal::DerivedProject.into());
        }
        let id = original_spelling(parent.as_str(), old_parents)
            .map_or_else(|| resolve_task(parent), Ok)?;
        Some(Destination::Task(id))
    } else {
        project.map(Destination::Project)
    };
    if written.iter().any(|location| {
        let WrittenLocation::Lines { project, parent } = location else {
            return false;
        };
        parent
            .as_ref()
            .map(|parent| Destination::Task(parent.id))
            .or_else(|| {
                project
                    .as_ref()
                    .map(|project| Destination::Project(project.id))
            })
            == destination
    }) {
        return Ok(None);
    }
    destination
        .map(Some)
        .ok_or_else(|| EditRefusal::ProjectRequired.into())
}

fn original_spelling(spelling: &str, shown: [Option<&SpelledId>; 2]) -> Option<EntityId> {
    shown
        .into_iter()
        .flatten()
        .find(|label| label.spelling == spelling)
        .map(|label| label.id)
}

fn same_side(draft: &ParentReference, written: &WrittenParent) -> bool {
    match (draft, written) {
        (ParentReference::Project(draft), WrittenParent::Project(written)) => {
            draft.as_str() == written.spelling
        }
        (ParentReference::Task(draft), WrittenParent::Task(written)) => {
            draft.as_str() == written.spelling
        }
        _ => false,
    }
}
