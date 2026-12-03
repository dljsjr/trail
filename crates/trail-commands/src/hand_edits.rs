use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use trail_backend::Backend;
use trail_file_format::ParsedFile;
use trail_hand_edits::{FileContext, FileKeys, FileKind, IdentityKey};
use trail_held_reason::{Diagnostic, RefusalKind};
use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_keys::DisplayKeys;
use trail_op::EntityType;
use trail_payload::{Assignment, RelationType, Target};
use trail_vocab::Vocabulary;

use crate::{
    CheckedFile, EditedFile, Error, FileContents, FilesByPath, IdentityConfig, Notice, ReadHeld,
    StoreTips, TaskFiles,
    state::{State, task_label, text},
    write::{EntityEdits, LockedSession, open_conflicts_for},
};

#[derive(Debug, thiserror::Error)]
pub enum FileRefusal {
    #[error("The file isn't UTF-8 text")]
    Encoding(#[from] std::str::Utf8Error),
    #[error(transparent)]
    Page(#[from] trail_file_format::Error),
    #[error(transparent)]
    Edit(#[from] trail_hand_edits::HeldReason),
    #[error("Trail doesn't have a record of what this file showed before the edit")]
    MissingBase,
    #[error("The file's task or project no longer exists")]
    MissingTarget,
    #[error("The file's task or project has changes from a newer version of Trail")]
    NewerTarget,
    #[error("Conflict {0} has changes from a newer version of Trail")]
    NewerConflict(OpId),
    #[error("The conflict lives on `{0}`, whose file has an edit Trail can't import")]
    HeldConflictHome(String),
    #[error(transparent)]
    PreviouslyHeld(Diagnostic),
}

impl FileRefusal {
    pub fn kind(&self) -> RefusalKind {
        match self {
            Self::Encoding(_) => RefusalKind::Encoding,
            Self::Page(_) => RefusalKind::Page,
            Self::Edit(_) | Self::HeldConflictHome(_) => RefusalKind::Edit,
            Self::MissingBase => RefusalKind::MissingBase,
            Self::MissingTarget => RefusalKind::MissingTarget,
            Self::NewerTarget | Self::NewerConflict(_) => RefusalKind::NewerTarget,
            Self::PreviouslyHeld(reason) => reason.kind,
        }
    }

    pub fn diagnostic(&self) -> Diagnostic {
        Diagnostic::capture(self.kind(), self)
    }
}

#[derive(Default)]
pub(crate) struct HeldFiles(BTreeMap<EntityId, HeldFile>);

struct HeldFile {
    path: PathBuf,
    reason: Arc<FileRefusal>,
}

impl HeldFiles {
    fn hold(
        &mut self,
        directory: &Path,
        file: &EditedFile,
        reason: FileRefusal,
    ) -> Arc<FileRefusal> {
        let reason = Arc::new(reason);
        self.0.insert(
            file.entity,
            HeldFile {
                path: directory.join(&file.relative),
                reason: reason.clone(),
            },
        );
        reason
    }

    fn hold_dependent_files(&mut self, directory: &Path, state: &State, plans: &mut [FilePlan]) {
        let mut keys = None;
        // A file can become held after an earlier file has already named it.
        loop {
            let mut changed = false;
            for (file, plan) in &mut *plans {
                let Ok(edit) = plan else { continue };
                let held_home = edit
                    .notes
                    .iter()
                    .find(|note| note.ty == EntityType::Task && self.0.contains_key(&note.home));
                if let Some(note) = held_home {
                    let task = task_label(note.home, keys.get_or_insert_with(|| state.task_keys()));
                    *plan =
                        Err(self.hold(directory, file, FileRefusal::HeldConflictHome(task.full())));
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    pub fn from_saved(held: Vec<ReadHeld>) -> Self {
        Self(
            held.into_iter()
                .map(|held| {
                    (
                        held.entity,
                        HeldFile {
                            path: held.path,
                            reason: Arc::new(FileRefusal::PreviouslyHeld(held.reason)),
                        },
                    )
                })
                .collect(),
        )
    }

    pub fn note_all(&self, notices: &mut Vec<Notice>, except: Option<EntityId>) {
        for (&id, file) in &self.0 {
            if except != Some(id) {
                notices.push(Notice::Held {
                    path: file.path.clone(),
                    reason: file.reason.clone(),
                });
            }
        }
    }

    pub fn skip(&self, entity: EntityId, key: &str, notices: &mut Vec<Notice>) -> bool {
        if let Some(file) = self.0.get(&entity) {
            notices.push(Notice::Skipped {
                key: key.to_owned(),
                path: file.path.clone(),
                reason: file.reason.clone(),
            });
            true
        } else {
            false
        }
    }

    pub fn refuse(
        &self,
        entity: EntityId,
        action: &'static str,
        key: impl FnOnce() -> String,
    ) -> Result<(), Error> {
        match self.0.get(&entity) {
            Some(held) => Err(Error::HeldEdit {
                action,
                key: key(),
                path: held.path.clone(),
                source: held.reason.clone(),
            }),
            None => Ok(()),
        }
    }
}

type EditsByEntity = BTreeMap<EntityId, EntityEdits>;

#[derive(Default)]
pub(crate) struct Edits {
    pub identities: EditsByEntity,
    pub projects: EditsByEntity,
    pub tasks: EditsByEntity,
}

impl Edits {
    pub fn is_empty(&self) -> bool {
        self.identities.is_empty() && self.projects.is_empty() && self.tasks.is_empty()
    }

    fn target(&mut self, ty: EntityType, entity: EntityId) -> &mut EntityEdits {
        match ty {
            EntityType::Project => &mut self.projects,
            EntityType::Task => &mut self.tasks,
            EntityType::Identity => &mut self.identities,
        }
        .entry(entity)
        .or_default()
    }
}

type FilePlan = (EditedFile, Result<FileEdit, Arc<FileRefusal>>);

struct FileEdit {
    ty: EntityType,
    assignments: Vec<Assignment>,
    notes: Vec<NoteResolution>,
}

struct NoteResolution {
    id: OpId,
    ty: EntityType,
    home: EntityId,
    targets: Vec<Target>,
}

fn open_note(state: &State, id: OpId) -> Result<Option<NoteResolution>, FileRefusal> {
    for (ty, entities) in [
        (EntityType::Task, &state.tasks),
        (EntityType::Project, &state.projects),
        (EntityType::Identity, &state.identities),
    ] {
        for (&home, entity) in entities {
            if let Some(open) = entity
                .projection
                .open_conflicts
                .iter()
                .find(|open| open.id == id)
            {
                if entity.projection.holds_newer_data {
                    return Err(FileRefusal::NewerConflict(id));
                }
                return Ok(Some(NoteResolution {
                    id,
                    ty,
                    home,
                    targets: open.conflict.targets.clone(),
                }));
            }
        }
    }
    Ok(None)
}

impl<B: Backend, C: IdentityConfig, R: TaskFiles> LockedSession<'_, B, C, R> {
    pub fn import_hand_edits(&mut self) -> Result<(), Error> {
        let tip_contents = self
            .task_files
            .contents(&self.state.view())
            .map_err(Error::CheckTaskFiles)?;
        let Some(found) = self
            .task_files
            .find_edits(&tip_contents)
            .map_err(Error::CheckTaskFiles)?
        else {
            return Ok(());
        };
        for tips in &found.recorded_tips {
            State::check_recorded_tips(self.store, tips, self.state.tips())?;
        }
        let mut bases = BTreeMap::new();
        let mut plans = Vec::new();
        for file in found.changed {
            let result = if let Some(base) = &file.base {
                let tip = Materialized {
                    state: &self.state,
                    contents: &tip_contents,
                };
                for tips in [&base.written].into_iter().chain(&base.interrupted) {
                    if tips != self.state.tips()
                        && let std::collections::btree_map::Entry::Vacant(entry) =
                            bases.entry(tips.clone())
                    {
                        let state = State::read_at(self.store, tips)?;
                        let contents = self
                            .task_files
                            .contents(&state.view())
                            .map_err(Error::CheckTaskFiles)?;
                        entry.insert((state, contents));
                    }
                }
                let snapshot = |tips: &StoreTips| {
                    if tips == self.state.tips() {
                        tip
                    } else {
                        let (state, contents) = &bases[tips];
                        Materialized { state, contents }
                    }
                };
                compare_file(
                    &file.bytes,
                    file.entity,
                    snapshot(&base.written),
                    tip,
                    base.interrupted.as_ref().map(snapshot),
                    self.vocabulary,
                )
            } else {
                Err(FileRefusal::MissingBase)
            };
            let result = result.map_err(|reason| self.held.hold(&found.directory, &file, reason));
            plans.push((file, result));
        }
        self.held
            .hold_dependent_files(&found.directory, &self.state, &mut plans);
        let mut edits = Edits::default();
        let mut checked = Vec::new();
        for (file, result) in plans {
            let result = match result {
                Ok(FileEdit {
                    ty,
                    assignments,
                    notes,
                }) => {
                    if !assignments.is_empty() {
                        edits.target(ty, file.entity).assignments = assignments;
                    }
                    for note in notes {
                        edits
                            .target(note.ty, note.home)
                            .notes
                            .insert(note.id, note.targets);
                    }
                    Ok(())
                }
                Err(reason) => Err(reason),
            };
            checked.push(CheckedFile { file, result });
        }
        self.import(edits)?;
        self.task_files
            .after_import(&self.state.view(), checked)
            .map_err(Error::CheckTaskFiles)
    }
}

#[derive(Clone, Copy)]
struct Materialized<'a> {
    state: &'a State,
    contents: &'a FilesByPath,
}

fn compare_file(
    bytes: &[u8],
    entity: EntityId,
    base: Materialized<'_>,
    tip: Materialized<'_>,
    interrupted: Option<Materialized<'_>>,
    vocabulary: &Vocabulary,
) -> Result<FileEdit, FileRefusal> {
    let tip_contents = tip.contents;
    let base_contents = base.contents;
    let tip = tip.state;
    let base = base.state;
    let (ty, kind) = if tip.tasks.contains_key(&entity) {
        (EntityType::Task, FileKind::Task)
    } else {
        (EntityType::Project, FileKind::Project)
    };
    let latest = tip.entity(ty, entity).ok_or(FileRefusal::MissingTarget)?;
    if latest.log.holds_operations_not_understood() {
        return Err(FileRefusal::NewerTarget);
    }
    let ancestor = base.entity(ty, entity).ok_or(FileRefusal::MissingBase)?;
    let base_file = contents_of(base_contents, entity).ok_or(FileRefusal::MissingBase)?;
    let tip_file = contents_of(tip_contents, entity).ok_or(FileRefusal::MissingTarget)?;
    let relations: Vec<RelationType> = if matches!(kind, FileKind::Task) {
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
                .chain(
                    interrupted
                        .and_then(|snapshot| snapshot.state.entity(ty, entity))
                        .into_iter()
                        .flat_map(|entity| &entity.projection.relations),
                )
                .map(|link| link.relation.clone()),
        );
        types.sort_unstable();
        types.dedup();
        types
    } else {
        Vec::new()
    };
    let interrupted_file = interrupted.and_then(|snapshot| contents_of(snapshot.contents, entity));
    let edited = trail_file_format::parse(
        std::str::from_utf8(bytes)?,
        &relations,
        base_file.body_in_conflict || interrupted_file.is_some_and(|file| file.body_in_conflict),
    )?;
    let base_file = parse_written(base_file, &relations)?;
    let tip_file = parse_written(tip_file, &relations)?;
    let interrupted_file = interrupted_file
        .map(|file| parse_written(file, &relations))
        .transpose()?;
    let base_entries = base.key_entries();
    let tip_entries = tip.key_entries();
    let base_tasks = DisplayKeys::new(&base_entries, base.min_key_length());
    let tip_tasks = DisplayKeys::new(&tip_entries, tip.min_key_length());
    let base_aliases = identity_aliases(base);
    let tip_aliases = identity_aliases(tip);
    let base_identities = identity_keys(base, &base_aliases);
    let tip_identities = identity_keys(tip, &tip_aliases);
    let interrupted_state = interrupted.map(|snapshot| snapshot.state);
    let interrupted_entries = interrupted_state.map(State::key_entries);
    let interrupted_tasks = interrupted_state
        .zip(interrupted_entries.as_deref())
        .map(|(state, entries)| DisplayKeys::new(entries, state.min_key_length()));
    let interrupted_aliases = interrupted_state.map(identity_aliases);
    let interrupted_identities = interrupted_state
        .zip(interrupted_aliases.as_ref())
        .map(|(state, aliases)| identity_keys(state, aliases));
    let interrupted_base = interrupted_file
        .as_ref()
        .zip(
            interrupted_tasks
                .as_ref()
                .zip(interrupted_identities.as_deref()),
        )
        .map(|(file, (tasks, identities))| (file, FileKeys { tasks, identities }));
    let context = FileContext {
        kind,
        base: FileKeys {
            tasks: &base_tasks,
            identities: &base_identities,
        },
        tip: FileKeys {
            tasks: &tip_tasks,
            identities: &tip_identities,
        },
        interrupted_base,
        vocabulary,
    };
    let plan = trail_hand_edits::compare(&edited, &base_file, &tip_file, &context)?;
    let replacements = plan.replacements.into_iter().filter(|assignment| {
        let part = assignment.part();
        open_conflicts_for(latest, &part).next().is_some()
            || latest.projection.value_for(&part) != Some(assignment.clone().into())
    });
    let mut assignments: Vec<_> = plan.assignments.into_iter().chain(replacements).collect();
    if matches!(kind, FileKind::Task)
        && let Some((field, value)) = trail_task::plan_resolution_change(
            vocabulary,
            |key| {
                latest
                    .projection
                    .fields
                    .get(&key.parse().expect("known field name"))
            },
            assignments.iter().filter_map(|edit| match edit {
                Assignment::Field { field, value } => Some((field, value)),
                _ => None,
            }),
        )
        .map_err(trail_hand_edits::HeldReason::from)?
    {
        assignments.insert(0, Assignment::Field { field, value });
    }
    let notes = plan
        .removed_notes
        .into_iter()
        .filter_map(|id| open_note(tip, id).transpose())
        .collect::<Result<_, _>>()?;
    Ok(FileEdit {
        ty,
        assignments,
        notes,
    })
}

fn contents_of(contents: &FilesByPath, entity: EntityId) -> Option<&FileContents> {
    contents.values().find(|file| file.entity == entity)
}

fn parse_written(
    file: &FileContents,
    relations: &[RelationType],
) -> Result<ParsedFile, FileRefusal> {
    Ok(trail_file_format::parse(
        std::str::from_utf8(&file.bytes)?,
        relations,
        file.body_in_conflict,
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
