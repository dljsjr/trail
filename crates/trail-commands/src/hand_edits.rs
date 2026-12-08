use std::collections::BTreeMap;

use trail_file_format::ParsedFile;
use trail_hand_edits::Written;
use trail_id::EntityId;
use trail_payload::Assignment;
use trail_schema::Schema;
use trail_views::State;

use crate::{
    CheckedFile, Error, FileContents, FileRefusal, FilesByPath, HandEdits, IdentityConfig,
    RejectedEdit, TaskFiles,
    md::{ComparisonNames, compare_assignments, with_implied_clear},
    write::LockedSession,
};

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
            .contents(&self.state.view(self.schema)?)
            .map_err(Error::CheckTaskFiles)?;
        let mut found = self.find_edits(&tip_contents)?;
        if let Some(HandEdits {
            recorded_tip: Some(tip),
            ..
        }) = &found
            && !self.store.has_commit(*tip)?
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
        let tip = Snapshot::new(&self.state, &tip_contents)?;
        for file in found.changed {
            let result = if let Some(base) = &file.base {
                if *base != self.state.tip()
                    && let std::collections::btree_map::Entry::Vacant(entry) = bases.entry(*base)
                {
                    let state = State::read_at(self.store, self.schema, *base)?;
                    let contents = self
                        .task_files
                        .contents(&state.view(self.schema)?)
                        .map_err(Error::CheckTaskFiles)?;
                    entry.insert((state, contents));
                }
                let earlier = bases
                    .get(base)
                    .map(|(state, contents)| Snapshot::new(state, contents))
                    .transpose()?;
                let base = earlier.as_ref().unwrap_or(&tip);
                compare_file(&file.bytes, file.entity, base, &tip, self.schema)?
            } else {
                Err(FileRefusal::MissingBase)
            };
            let result = match (result, self.state.task(file.entity)) {
                (Ok(edit), Some(read)) => with_implied_clear(
                    self.schema,
                    &read.entity.status,
                    read.entity.resolution.as_ref(),
                    edit.assignments,
                )?
                .map(|assignments| FileEdit {
                    file_type: edit.file_type,
                    assignments,
                }),
                (result, _) => result,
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
        let mut refused = self.import(edits)?;
        for file in &mut checked {
            if file.refusal.is_none()
                && let Some(reason) = refused.remove(&file.file.entity)
            {
                file.refusal = Some(reason.into());
            }
        }
        let rejected = self
            .task_files
            .write(&self.state.view(self.schema)?, checked)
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
    names: ComparisonNames<'a>,
}

impl<'a> Snapshot<'a> {
    fn new(state: &'a State, contents: &'a FilesByPath) -> Result<Self, trail_views::Error> {
        Ok(Self {
            state,
            contents,
            names: ComparisonNames::new(state)?,
        })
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
        Ok(self
            .names
            .written(file_type.parse(&file.bytes, schema, file.body_in_conflict)?))
    }
}

fn compare_file(
    bytes: &[u8],
    entity: EntityId,
    base: &Snapshot<'_>,
    tip: &Snapshot<'_>,
    schema: &Schema,
) -> Result<Result<FileEdit, FileRefusal>, Error> {
    let files = || -> Result<_, FileRefusal> {
        let file_type = if tip.state.task(entity).is_some() {
            FileType::Task
        } else if tip.state.project(entity).is_some() {
            FileType::Project
        } else {
            return Err(FileRefusal::MissingTarget);
        };
        let base_contents = base.contents_of(entity).ok_or(FileRefusal::MissingBase)?;
        let tip_contents = tip.contents_of(entity).ok_or(FileRefusal::MissingTarget)?;
        // The edited file started as the base, so it has a body block where that had one.
        let edited = file_type.parse(bytes, schema, base_contents.body_in_conflict)?;
        let base = base.written(base_contents, file_type, schema)?;
        let tip = tip.written(tip_contents, file_type, schema)?;
        Ok((file_type, edited, base, tip))
    };
    let (file_type, edited, base, tip) = match files() {
        Ok(files) => files,
        Err(reason) => return Ok(Err(reason)),
    };
    Ok(
        compare_assignments(entity, &edited, &base, &tip, schema)?.map(|assignments| FileEdit {
            file_type,
            assignments,
        }),
    )
}
