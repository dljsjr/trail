use std::collections::BTreeMap;

use trail_file_format::ParsedFile;
use trail_hand_edits::Written;
use trail_id::EntityId;
use trail_identity_labels::Identities;
use trail_keys::{DisplayKeys, TaskKeyEntry};
use trail_op::EntityType;
use trail_payload::Assignment;
use trail_schema::Schema;

use crate::{
    CheckedFile, Error, FileContents, FilesByPath, HandEdits, IdentityConfig, RejectedEdit,
    TaskFiles, state::State, write::LockedSession,
};

#[derive(Debug, thiserror::Error)]
pub enum FileRefusal {
    #[error("The file isn't UTF-8 text")]
    Encoding(#[from] std::str::Utf8Error),
    #[error(transparent)]
    Page(#[from] trail_file_format::Error),
    #[error(transparent)]
    Edit(#[from] trail_hand_edits::EditRefusal),
    #[error("Trail doesn't have a record of what this file showed before the edit")]
    MissingBase,
    #[error("The file's task or project no longer exists")]
    MissingTarget,
    #[error("The file changed while Trail was writing it")]
    LateEdit,
}

type EditsByEntity = BTreeMap<EntityId, Vec<Assignment>>;

#[derive(Default)]
pub(crate) struct Edits {
    pub projects: EditsByEntity,
    pub tasks: EditsByEntity,
}

impl Edits {
    pub fn is_empty(&self) -> bool {
        self.projects.is_empty() && self.tasks.is_empty()
    }
}

#[derive(Clone, Copy)]
enum FileType {
    Task,
    Project,
}

impl FileType {
    fn entity_type(self) -> EntityType {
        match self {
            Self::Task => EntityType::Task,
            Self::Project => EntityType::Project,
        }
    }

    fn parse(
        self,
        bytes: &[u8],
        schema: &Schema,
        body_in_conflict: bool,
    ) -> Result<ParsedFile, FileRefusal> {
        let text = std::str::from_utf8(bytes)?;
        Ok(match self {
            Self::Task => trail_file_format::parse_task(text, schema, body_in_conflict)?,
            Self::Project => trail_file_format::parse_project(text, body_in_conflict)?,
        })
    }
}

struct FileEdit {
    file_type: FileType,
    assignments: Vec<Assignment>,
}

impl<C: IdentityConfig, R: TaskFiles> LockedSession<'_, C, R> {
    fn find_edits(&self, tip: &FilesByPath) -> Result<Option<HandEdits>, Error> {
        self.task_files
            .find_edits(tip)
            .map_err(Error::CheckTaskFiles)
    }

    pub fn import_hand_edits(&mut self) -> Result<(), Error> {
        let tip_contents = self
            .task_files
            .contents(&self.state.view())
            .map_err(Error::CheckTaskFiles)?;
        let mut found = self.find_edits(&tip_contents)?;
        if let Some(HandEdits {
            recorded_tips: Some(tips),
            ..
        }) = &found
            && !State::has_commits(self.store, tips)
        {
            self.task_files
                .discard_manifest()
                .map_err(Error::CheckTaskFiles)?;
            found = self.find_edits(&tip_contents)?;
        }
        let Some(found) = found else {
            return Ok(());
        };
        let mut bases = BTreeMap::new();
        let mut plans = Vec::new();
        for file in found.changed {
            let result = if let Some(base) = &file.base {
                if base != self.state.tips()
                    && let std::collections::btree_map::Entry::Vacant(entry) = bases.entry(*base)
                {
                    let state = State::read_at(self.store, self.schema, base)?;
                    let contents = self
                        .task_files
                        .contents(&state.view())
                        .map_err(Error::CheckTaskFiles)?;
                    entry.insert((state, contents));
                }
                let tip = Snapshot::new(&self.state, &tip_contents);
                let earlier = bases
                    .get(base)
                    .map(|(state, contents)| Snapshot::new(state, contents));
                let base = earlier.as_ref().unwrap_or(&tip);
                compare_file(&file.bytes, file.entity, base, &tip, self.schema)
            } else {
                Err(FileRefusal::MissingBase)
            };
            plans.push((file, result));
        }
        let mut edits = Edits::default();
        let mut checked = Vec::new();
        for (file, result) in plans {
            let refusal = match result {
                Ok(FileEdit {
                    file_type,
                    assignments,
                }) => {
                    if !assignments.is_empty() {
                        let group = match file_type {
                            FileType::Task => &mut edits.tasks,
                            FileType::Project => &mut edits.projects,
                        };
                        group.insert(file.entity, assignments);
                    }
                    None
                }
                Err(reason) => Some(reason),
            };
            checked.push(CheckedFile { file, refusal });
        }
        self.import(edits)?;
        let rejected = self
            .task_files
            .write(&self.state.view(), checked)
            .map_err(Error::CheckTaskFiles)?;
        reject(rejected, false)
    }
}

/// Fails if a write saved a file aside.
pub(crate) fn reject(edits: Vec<RejectedEdit>, change_saved: bool) -> Result<(), Error> {
    if edits.is_empty() {
        Ok(())
    } else {
        Err(Error::Rejected {
            edits,
            change_saved,
        })
    }
}

/// What one state of the store gives a comparison: the files that Trail writes
/// from it, and how it names tasks and identities.
struct Snapshot<'a> {
    state: &'a State,
    contents: &'a FilesByPath,
    task_keys: Vec<TaskKeyEntry<'a>>,
    identities: Identities<'a>,
}

impl<'a> Snapshot<'a> {
    fn new(state: &'a State, contents: &'a FilesByPath) -> Self {
        Self {
            state,
            contents,
            task_keys: state.key_entries(),
            identities: state.identity_names(),
        }
    }

    fn contents_of(&self, entity: EntityId) -> Option<&'a FileContents> {
        self.contents.values().find(|file| file.entity == entity)
    }

    /// One of these files, read back, with this state's names.
    fn written(
        &self,
        file: &FileContents,
        file_type: FileType,
        schema: &Schema,
    ) -> Result<Written<'_>, FileRefusal> {
        Ok(Written {
            file: file_type.parse(&file.bytes, schema, file.body_in_conflict)?,
            tasks: DisplayKeys::new(&self.task_keys, self.state.min_key_length()),
            identities: &self.identities,
        })
    }
}

fn compare_file(
    bytes: &[u8],
    entity: EntityId,
    base: &Snapshot<'_>,
    tip: &Snapshot<'_>,
    schema: &Schema,
) -> Result<FileEdit, FileRefusal> {
    let file_type = if tip.state.tasks.contains_key(&entity) {
        FileType::Task
    } else {
        FileType::Project
    };
    let latest = tip
        .state
        .entity(file_type.entity_type(), entity)
        .ok_or(FileRefusal::MissingTarget)?;
    let base_contents = base.contents_of(entity).ok_or(FileRefusal::MissingBase)?;
    let tip_contents = tip.contents_of(entity).ok_or(FileRefusal::MissingTarget)?;
    // The edited file started as the base, so it has a body block where that had one.
    let edited = file_type.parse(bytes, schema, base_contents.body_in_conflict)?;
    let base = base.written(base_contents, file_type, schema)?;
    let tip = tip.written(tip_contents, file_type, schema)?;
    let mut assignments = trail_hand_edits::compare(&edited, &base, &tip, schema)?;
    if matches!(file_type, FileType::Task)
        && let Some(clear) = trail_task::plan_resolution_change(
            schema,
            |key| latest.projection.fields.get(key),
            &assignments,
        )
        .map_err(trail_hand_edits::EditRefusal::from)?
    {
        assignments.insert(0, clear);
    }
    Ok(FileEdit {
        file_type,
        assignments,
    })
}
