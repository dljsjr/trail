use std::{collections::BTreeSet, error::Error, fs, path::PathBuf, rc::Rc};

use trail_commands::{
    CheckedFile, EditedFile, FileContents, FilesByPath, HandEdits, ReadCheck, RejectedEdit,
    Session, TaskFiles, TaskFilesError,
};
use trail_id::EntityId;
use trail_jcs::Value;
use trail_object_id::ObjectId;
use trail_recovery::{Recover, Recovery};
use trail_schema::fields;
use trail_store::Store;
use trail_views::{StoreView, TaskView};

use super::{board_for_show, create_task};
use crate::CloneConfig;

const BAD_LABEL: &str = "Nobody known";

#[test]
fn an_unreadable_written_identity_stops_the_command_without_touching_the_edit() {
    let (repo, mut session) = board_for_show();
    let task = create_task(&mut session, "Keep my draft");
    let before = repo.open().tip().unwrap().unwrap();
    let path = repo.path().join("edited.md");
    let saved = repo.path().join("rejected.md");
    let edited = file_with_assignee(&task, &task.reporter.id.to_string());
    fs::write(&path, &edited).unwrap();
    let mut session = Session::open(
        Store::open(repo.open()).unwrap(),
        CloneConfig::default(),
        UnreadableLabel {
            path: path.clone(),
            saved: saved.clone(),
            base: before,
        },
        Rc::new(()),
        crate::schema(),
    );

    let error = session.task_show(&task.key.parse().unwrap()).unwrap_err();

    assert_eq!(error.recovery(), Some(Recovery::Bug), "{error}");
    assert!(error.to_string().contains(&task.id.to_string()), "{error}");
    let reason = error.source().unwrap().to_string();
    assert!(
        reason.contains("`assignee`") && reason.contains(BAD_LABEL),
        "{reason}"
    );
    assert_eq!(repo.open().tip().unwrap(), Some(before));
    assert_eq!(fs::read(path).unwrap(), edited);
    assert!(!saved.exists());
}

fn file_with_assignee(task: &TaskView, label: &str) -> Vec<u8> {
    let mut file = trail_views::task_file(task);
    let (_, value) = file
        .fields
        .iter_mut()
        .find(|(field, _)| *field == fields::ASSIGNEE)
        .unwrap();
    *value = Value::String(label.into());
    file.write().unwrap().into_bytes()
}

struct UnreadableLabel {
    path: PathBuf,
    saved: PathBuf,
    base: ObjectId,
}

impl TaskFiles for UnreadableLabel {
    fn check_unchanged(
        &mut self,
        _: Option<&BTreeSet<EntityId>>,
    ) -> Result<ReadCheck, TaskFilesError> {
        Ok(ReadCheck::Changed)
    }

    fn contents(&self, view: &StoreView) -> Result<FilesByPath, TaskFilesError> {
        let task = view.tasks.first().unwrap();
        Ok(FilesByPath::from([(
            "APP/task.md".into(),
            FileContents {
                entity: task.id,
                bytes: file_with_assignee(task, BAD_LABEL),
                body_in_conflict: false,
            },
        )]))
    }

    fn find_edits(&self, tip: &FilesByPath) -> Result<Option<HandEdits>, TaskFilesError> {
        let (relative, contents) = tip.first_key_value().unwrap();
        Ok(Some(HandEdits {
            directory: self.path.parent().unwrap().to_path_buf(),
            recorded_tip: Some(self.base),
            changed: vec![EditedFile {
                relative: relative.clone(),
                entity: contents.entity,
                bytes: fs::read(&self.path).unwrap(),
                base: Some(self.base),
            }],
        }))
    }

    fn write(
        &mut self,
        _: &StoreView,
        checked: Vec<CheckedFile>,
    ) -> Result<Vec<RejectedEdit>, TaskFilesError> {
        let Some(reason) = checked.into_iter().find_map(|entry| entry.refusal) else {
            return Ok(Vec::new());
        };
        fs::rename(&self.path, &self.saved).unwrap();
        Ok(vec![RejectedEdit {
            path: self.path.clone(),
            saved: self.saved.clone(),
            reason,
            current: None,
        }])
    }
}
