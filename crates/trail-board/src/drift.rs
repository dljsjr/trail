use std::{collections::BTreeMap, fmt::Display, path::PathBuf, sync::Arc};

use trail_backend::Backend;
use trail_drift::{IdentityKey, PageContext, PageKeys, PageKind};
use trail_id::EntityId;
use trail_jcs::Value;
use trail_keys::BoardKeys;
use trail_op::EntityType;
use trail_page::Page;
use trail_payload::{Assignment, RelationType};
use trail_render_record::{Hash, Held, Pinned};
use trail_vocab::Vocabulary;

use crate::{
    BoardRenderer, Error, IdentityConfig, RenderUpdate, RenderedPage, RenderedPages,
    state::{State, text},
    write::LockedBoard,
};

#[derive(Debug, thiserror::Error)]
pub enum FileRefusal {
    #[error("The file isn't UTF-8 text")]
    Encoding(#[from] std::str::Utf8Error),
    #[error(transparent)]
    Page(#[from] trail_page::Error),
    #[error(transparent)]
    Edit(#[from] trail_drift::HeldReason),
    #[error("Trail doesn't have a record of what this file showed before the edit")]
    MissingBase,
    #[error("The file's task or project no longer exists")]
    MissingTarget,
    #[error("The file's task or project has changes from a newer version of Trail")]
    NewerTarget,
}

#[derive(Default)]
pub(crate) struct HeldFiles(BTreeMap<EntityId, HeldFile>);

struct HeldFile {
    path: PathBuf,
    reason: Arc<FileRefusal>,
}

impl HeldFiles {
    pub fn refuse(&self, entity: EntityId) -> Result<(), Error> {
        match self.0.get(&entity) {
            Some(held) => Err(Error::HeldEdit {
                path: held.path.clone(),
                source: held.reason.clone(),
            }),
            None => Ok(()),
        }
    }
}

struct HeldWarning<'a>(&'a HeldFile);

impl Display for HeldWarning<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let HeldFile { path, reason } = self.0;
        write!(
            f,
            "Warning: Couldn't import an edit to {}: {}.",
            path.display(),
            explanation(reason.as_ref())
        )
    }
}

fn explanation(error: &(dyn std::error::Error + 'static)) -> String {
    let mut out = error.to_string();
    let mut cause = error.source();
    while let Some(error) = cause {
        out.push_str(": ");
        out.push_str(&error.to_string());
        cause = error.source();
    }
    out
}

type Assignments = BTreeMap<EntityId, Vec<Assignment>>;

#[derive(Default)]
pub(crate) struct Edits {
    pub projects: Assignments,
    pub tasks: Assignments,
}

impl Edits {
    pub fn is_empty(&self) -> bool {
        self.projects.is_empty() && self.tasks.is_empty()
    }

    fn insert(&mut self, ty: EntityType, entity: EntityId, assignments: Vec<Assignment>) {
        match ty {
            EntityType::Project => &mut self.projects,
            EntityType::Task => &mut self.tasks,
            EntityType::Identity => unreachable!("identities don't have files"),
        }
        .insert(entity, assignments);
    }
}

impl<B: Backend, C: IdentityConfig, R: BoardRenderer> LockedBoard<'_, B, C, R> {
    pub fn prelude(&mut self) -> Result<(), Error> {
        let tip_pages = self
            .renderer
            .pages(&self.state.view())
            .map_err(Error::CheckRender)?;
        let Some(scan) = self.renderer.scan(&tip_pages).map_err(Error::CheckRender)? else {
            return Ok(());
        };
        let mut bases = BTreeMap::new();
        if let Some(record) = &scan.record {
            let pins = record.pinned.values().filter_map(|pin| pin.base.as_ref());
            for tips in [&record.tips]
                .into_iter()
                .chain(record.intent.iter().map(|intent| &intent.tips))
                .chain(pins)
            {
                if tips != self.state.tips() && !bases.contains_key(tips) {
                    let state = State::read_at(self.store, tips)?;
                    let pages = self
                        .renderer
                        .pages(&state.view())
                        .map_err(Error::CheckRender)?;
                    bases.insert(tips.clone(), (state, pages));
                }
            }
        }
        let mut updates = RenderUpdate::default();
        let mut edits = Edits::default();
        for (path, bytes) in scan.changed {
            let record = scan.record.as_ref();
            let pin = record.and_then(|record| record.pinned.get(&path));
            let entry = record.and_then(|record| record.files.get(&path));
            let base_tips = match pin {
                Some(pin) => pin.base.as_ref(),
                None => entry.map(|_| &record.expect("a recorded file has a record").tips),
            };
            let base = base_tips.map(|tips| {
                if tips == self.state.tips() {
                    (&self.state, &tip_pages)
                } else {
                    let (state, pages) = &bases[tips];
                    (state, pages)
                }
            });
            let entity = pin
                .map(|pin| pin.entity)
                .or_else(|| entry.map(|entry| entry.entity))
                .or_else(|| tip_pages.get(&path).map(|page| page.entity))
                .expect("scanned path belongs to a rendered page");
            let hash = Hash::of(&bytes);
            let result = match base {
                Some((state, pages)) => compare_file(
                    &bytes,
                    entity,
                    state,
                    pages,
                    &self.state,
                    &tip_pages,
                    self.vocabulary,
                ),
                None => Err(FileRefusal::MissingBase),
            };
            match result {
                Ok((ty, assignments)) => {
                    updates.accepted.insert(path, hash);
                    if !assignments.is_empty() {
                        edits.insert(ty, entity, assignments);
                    }
                }
                Err(reason) => {
                    updates.pinned.insert(
                        path.clone(),
                        Pinned {
                            entity,
                            base: base_tips.cloned(),
                            held: Some(Held {
                                hash,
                                reason: explanation(&reason),
                            }),
                        },
                    );
                    let held = HeldFile {
                        path: scan.directory.join(path),
                        reason: Arc::new(reason),
                    };
                    (self.notify)(&HeldWarning(&held));
                    self.held.0.insert(entity, held);
                }
            }
        }
        self.import(edits)?;
        self.renderer
            .after_import(&self.state.view(), updates)
            .map_err(Error::CheckRender)
    }
}

fn compare_file(
    bytes: &[u8],
    entity: EntityId,
    base: &State,
    base_pages: &RenderedPages,
    tip: &State,
    tip_pages: &RenderedPages,
    vocabulary: &Vocabulary,
) -> Result<(EntityType, Vec<Assignment>), FileRefusal> {
    let (ty, kind) = if tip.tasks.contains_key(&entity) {
        (EntityType::Task, PageKind::Task)
    } else {
        (EntityType::Project, PageKind::Project)
    };
    let latest = tip.entity(ty, entity).ok_or(FileRefusal::MissingTarget)?;
    if latest.log.holds_operations_not_understood() {
        return Err(FileRefusal::NewerTarget);
    }
    let ancestor = base.entity(ty, entity).ok_or(FileRefusal::MissingBase)?;
    let base_page = page_of(base_pages, entity).ok_or(FileRefusal::MissingBase)?;
    let tip_page = page_of(tip_pages, entity).ok_or(FileRefusal::MissingTarget)?;
    let relations: Vec<RelationType> = if matches!(kind, PageKind::Task) {
        let mut types: Vec<_> = vocabulary
            .relation_types()
            .iter()
            .map(|relation| {
                relation
                    .as_str()
                    .parse()
                    .expect("vocabulary names are valid")
            })
            .collect();
        types.extend(
            ancestor
                .projection
                .relations
                .iter()
                .chain(&latest.projection.relations)
                .map(|link| link.relation.clone()),
        );
        types.sort_unstable();
        types.dedup();
        types
    } else {
        Vec::new()
    };
    let edited = trail_page::parse(std::str::from_utf8(bytes)?, &relations, false)?;
    let base_page = parse_rendered(base_page, &relations)?;
    let tip_page = parse_rendered(tip_page, &relations)?;
    let base_entries = base.key_entries();
    let tip_entries = tip.key_entries();
    let base_tasks = BoardKeys::new(&base_entries, base.min_key_length());
    let tip_tasks = BoardKeys::new(&tip_entries, tip.min_key_length());
    let base_aliases = identity_aliases(base);
    let tip_aliases = identity_aliases(tip);
    let base_identities = identity_keys(base, &base_aliases);
    let tip_identities = identity_keys(tip, &tip_aliases);
    let context = PageContext {
        kind,
        base: PageKeys {
            tasks: &base_tasks,
            identities: &base_identities,
        },
        tip: PageKeys {
            tasks: &tip_tasks,
            identities: &tip_identities,
        },
        vocabulary,
    };
    Ok((
        ty,
        trail_drift::compare(&edited, &base_page, &tip_page, &context)?,
    ))
}

fn page_of(pages: &RenderedPages, entity: EntityId) -> Option<&RenderedPage> {
    pages.values().find(|page| page.entity == entity)
}

fn parse_rendered(page: &RenderedPage, relations: &[RelationType]) -> Result<Page, FileRefusal> {
    Ok(trail_page::parse(
        std::str::from_utf8(&page.bytes)?,
        relations,
        false,
    )?)
}

fn identity_aliases(state: &State) -> BTreeMap<EntityId, Vec<&str>> {
    let field = "aliases".parse().expect("known field name");
    state
        .identities
        .iter()
        .filter_map(|(&id, entity)| {
            let Value::Array(values) = entity.projection.fields.get(&field)? else {
                return None;
            };
            let strings = values
                .iter()
                .filter_map(|value| match value {
                    Value::String(text) => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            Some((id, strings))
        })
        .collect()
}

fn identity_keys<'a>(
    state: &'a State,
    aliases: &'a BTreeMap<EntityId, Vec<&'a str>>,
) -> Vec<IdentityKey<'a>> {
    state
        .identities
        .iter()
        .map(|(&id, entity)| IdentityKey {
            id,
            name: text(&entity.projection, "name"),
            aliases: aliases.get(&id).map_or(&[], Vec::as_slice),
        })
        .collect()
}
