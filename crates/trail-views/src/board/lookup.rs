use trail_cache::{Cache, Doubt, EdgeKind, IdPrefix, ProjectRow, RowData, TaskRow};
use trail_entity::{Identity, Task};
use trail_id::EntityId;
use trail_identity_labels::{Identities, IdentityNames};
use trail_keys::{
    MIN_KEY_LENGTH, ProjectKey, ResolveError, TaskQuery, TaskRef, key_with, resolve_mention_with,
    resolve_with,
};
use trail_op::EntityType;
use trail_rules::{Edge, Query, RuleRow};
use trail_schema::{UNASSIGNED, UNASSIGNED_NAME};

use super::{PinnedBoard, parents::Parents};
use crate::{Error, ProjectView};

pub struct IdentityRows(Vec<(EntityId, Identity)>);

impl IdentityRows {
    pub fn names(&self) -> Identities<'_> {
        self.names_including(None)
    }

    pub(super) fn names_including<'a>(
        &'a self,
        extra: Option<(EntityId, IdentityNames<'a>)>,
    ) -> Identities<'a> {
        self.0
            .iter()
            .map(|(id, person)| {
                (
                    *id,
                    IdentityNames {
                        name: person.name.as_str(),
                        aliases: person.aliases.iter().map(String::as_str).collect(),
                    },
                )
            })
            .chain(extra)
            .chain([(
                UNASSIGNED,
                IdentityNames {
                    name: UNASSIGNED_NAME,
                    aliases: Vec::new(),
                },
            )])
            .collect()
    }
}

pub(super) fn read_task(cache: &Cache<'_>, id: EntityId) -> Result<Option<TaskRow>, Doubt> {
    Ok(cache.row(id)?.and_then(|row| match row.data {
        RowData::Task(task) => Some(*task),
        _ => None,
    }))
}

impl PinnedBoard<'_> {
    pub fn contains(&self, kind: EntityType, id: EntityId) -> bool {
        self.cache.contains(kind, id)
    }

    pub fn task(&self, id: EntityId) -> Result<Option<TaskRow>, Error> {
        Ok(read_task(&self.cache, id)?)
    }

    pub fn require_task(&self, id: EntityId) -> Result<TaskRow, Error> {
        Ok(self.task(id)?.ok_or(trail_cache::Doubt)?)
    }

    pub fn project(&self, id: EntityId) -> Result<Option<ProjectRow>, Error> {
        Ok(self.cache.row(id)?.and_then(|row| match row.data {
            RowData::Project(project) => Some(project),
            _ => None,
        }))
    }

    pub fn projects_by_key(&self) -> Result<Vec<(EntityId, ProjectRow)>, Error> {
        let mut projects = self.projects().collect::<Result<Vec<_>, _>>()?;
        projects.sort_by(|(_, a), (_, b)| a.key.as_str().cmp(b.key.as_str()));
        Ok(projects)
    }

    fn projects(&self) -> impl Iterator<Item = Result<(EntityId, ProjectRow), Error>> + '_ {
        self.cache.ids(EntityType::Project).map(|id| {
            let row = self.project(id)?.ok_or(trail_cache::Doubt)?;
            Ok((id, row))
        })
    }

    pub fn project_view_from_row(
        &self,
        id: EntityId,
        row: &ProjectRow,
    ) -> Result<ProjectView, Error> {
        let body = self.require_body(id)?;
        Ok(ProjectView::from_row(id, row, body))
    }

    pub fn projects_matching_key<'a>(
        &'a self,
        key: &'a ProjectKey,
    ) -> impl Iterator<Item = Result<(EntityId, ProjectRow), Error>> + 'a {
        self.projects().filter(move |project| match project {
            Ok((_, row)) => row.key == *key,
            Err(_) => true,
        })
    }

    pub fn project_by_key(&self, key: &ProjectKey) -> Result<(EntityId, ProjectRow), Error> {
        let mut selected = None;
        for project in self.projects_matching_key(key) {
            if selected.replace(project?).is_some() {
                return Err(Error::AmbiguousProject(key.clone()));
            }
        }
        selected.ok_or_else(|| Error::ProjectNotFound(key.clone()))
    }

    pub fn identity(&self, id: EntityId) -> Result<Option<Identity>, Error> {
        Ok(self.cache.row(id)?.and_then(|row| match row.data {
            RowData::Identity(identity) => Some(identity),
            _ => None,
        }))
    }

    pub fn identities(&self) -> Result<IdentityRows, Error> {
        let mut rows = Vec::new();
        for id in self.cache.ids(EntityType::Identity) {
            if let Some(identity) = self.identity(id)? {
                rows.push((id, identity));
            }
        }
        Ok(IdentityRows(rows))
    }

    pub(super) fn require_body(&self, id: EntityId) -> Result<String, Error> {
        Ok(self.cache.body(id)?.ok_or(trail_cache::Doubt)?)
    }

    pub fn resolve_task(&self, reference: &TaskRef) -> Result<EntityId, Error> {
        resolve_with(reference, |query| self.task_candidates(query))
    }

    pub fn mention_task(&self, reference: &TaskRef) -> Result<Option<EntityId>, Error> {
        match resolve_mention_with(reference, |query| self.task_candidates(query)) {
            Ok(id) => Ok(Some(id)),
            Err(Error::Resolve(ResolveError::NotFound(_))) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn task_candidates(&self, query: TaskQuery<'_>) -> Result<Vec<(EntityId, EntityId)>, Error> {
        match query {
            TaskQuery::Exact { id, project } => {
                let mut candidates = Vec::new();
                if self.contains(EntityType::Task, id)
                    && self.matches_project(id, project, &Parents::new())?
                {
                    candidates.push((id, id));
                }
                Ok(candidates)
            }
            TaskQuery::Legacy(key) => self
                .cache
                .legacy_key(key)
                .map(|result| result.map(|id| (id, id)).map_err(Error::from))
                .collect(),
            TaskQuery::Prefix { text, project } => {
                let Ok(prefix) = text.parse::<IdPrefix>() else {
                    return Ok(Vec::new());
                };
                Ok(self
                    .neighbors(prefix, project, &Parents::new())?
                    .into_iter()
                    .map(|id| (id, id))
                    .collect())
            }
        }
    }

    pub fn task_key(&self, id: EntityId) -> Result<Option<String>, Error> {
        self.task_key_including(id, &Parents::new(), None)
    }

    pub(super) fn task_key_including(
        &self,
        id: EntityId,
        parents: &Parents,
        proposed: Option<&Task>,
    ) -> Result<Option<String>, Error> {
        if !parents.contains_key(&id) && !self.contains(EntityType::Task, id) {
            return Ok(None);
        }
        let parent = self.parent_from(id, parents)?;
        let project = self.location(parent, parents)?.project();
        self.key_including(id, project, parents, proposed)
    }

    pub(super) fn key_including(
        &self,
        id: EntityId,
        project_id: Option<EntityId>,
        parents: &Parents,
        proposed: Option<&Task>,
    ) -> Result<Option<String>, Error> {
        let Some(project_id) = project_id else {
            return Ok(None);
        };
        let Some(project) = self.project(project_id)? else {
            return Err(trail_cache::Doubt.into());
        };
        let prefix = IdPrefix::from_id(id, MIN_KEY_LENGTH);
        let mut neighbors = self.neighbors(prefix, Some(project.key.as_str()), parents)?;
        if let Some(task) = proposed
            && task.id != id
            && !self.contains(EntityType::Task, task.id)
            && prefix.contains(task.id)
            && self.matches_project(task.id, Some(project.key.as_str()), parents)?
        {
            neighbors.push(task.id);
        }
        key_with(id, Some(&project.key), neighbors, |key| {
            if proposed.is_some_and(|task| {
                task.id != id && task.legacy_keys.iter().flatten().any(|claim| claim == key)
            }) {
                return Ok(false);
            }
            for owner in self.cache.legacy_key(key) {
                let owner = owner?;
                if owner != id && proposed.is_none_or(|task| task.id != owner) {
                    return Ok(false);
                }
            }
            Ok(true)
        })
        .map(Some)
    }

    fn neighbors(
        &self,
        prefix: IdPrefix,
        project: Option<&str>,
        parents: &Parents,
    ) -> Result<Vec<EntityId>, Error> {
        let mut ids = Vec::new();
        for id in self.cache.prefix(EntityType::Task, prefix) {
            if self.matches_project(id, project, parents)? {
                ids.push(id);
            }
        }
        Ok(ids)
    }

    fn matches_project(
        &self,
        id: EntityId,
        project: Option<&str>,
        parents: &Parents,
    ) -> Result<bool, Error> {
        let Some(key) = project else { return Ok(true) };
        let parent = self.parent_from(id, parents)?;
        let Some(project) = self.location(parent, parents)?.project() else {
            return Ok(false);
        };
        Ok(self
            .project(project)?
            .is_some_and(|project| project.key.as_str() == key))
    }

    pub(super) fn parent_from(&self, id: EntityId, parents: &Parents) -> Result<EntityId, Error> {
        match parents.get(&id) {
            Some(&parent) => Ok(parent),
            None => Ok(self.require_task(id)?.parent),
        }
    }

    pub(super) fn rule_row(&self, task: &TaskRow) -> RuleRow {
        RuleRow {
            status: task.status.clone(),
            resolution: task.resolution.clone(),
            parent: (self.parent_type(task.parent) == Some(EntityType::Task))
                .then_some(task.parent),
            relations: task.relations.clone(),
        }
    }
}

impl Query for PinnedBoard<'_> {
    type Error = Error;

    fn row(&self, id: EntityId) -> Result<Option<RuleRow>, Error> {
        Ok(self.task(id)?.as_ref().map(|task| self.rule_row(task)))
    }

    fn edges_in(&self, target: EntityId, edge: Edge<'_>) -> Result<Vec<EntityId>, Error> {
        let kind = match edge {
            Edge::Parent => EdgeKind::Parent,
            Edge::Relation(relation) => EdgeKind::Relation(relation),
        };
        Ok(self.cache.edges_in(target, kind).collect())
    }
}
