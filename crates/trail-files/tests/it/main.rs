mod ignore;
mod layout;
mod manifest;
mod messages;
mod safety;
mod session;
mod stop;

use std::fs;
use std::path::{Path, PathBuf};

use trail_commands::{CheckedFile, EditedFile, FileRefusal, RejectedEdit, TaskFiles};
use trail_file_manifest::{Manifest, ManifestFile};
use trail_files::TaskDirectory;
use trail_id::EntityId;
use trail_layout::Tips;
use trail_schema::{Schema, UNASSIGNED, UNASSIGNED_NAME};
use trail_testkit::Fixture;
use trail_views::{Label, ProjectView, StoreView, TaskView};

pub fn id(prefix: &str) -> EntityId {
    format!("{prefix:0<52}").parse().unwrap()
}

pub const CREATED: u64 = 1_795_737_600_000;
pub const UPDATED: u64 = 1_795_867_200_000;

pub fn project_label(key: &str, id_prefix: &str) -> Label {
    Label {
        id: id(id_prefix),
        name: Some(key.to_owned()),
    }
}

/// A task in project `APP` (id `p`) whose id starts with `id_prefix` and whose
/// display key is `key`.
pub fn task(key: &str, id_prefix: &str, title: &str) -> TaskView {
    let schema = Schema::format_1();
    let nobody = Label {
        id: UNASSIGNED,
        name: Some(UNASSIGNED_NAME.to_owned()),
    };
    TaskView {
        id: id(id_prefix),
        key: key.to_owned(),
        project: project_label("APP", "p"),
        kind: schema.parse_task_kind("task").unwrap(),
        parent: None,
        title: title.parse().unwrap(),
        status: schema.parse_task_status("not started").unwrap(),
        priority: schema.parse_task_priority("medium").unwrap(),
        resolution: None,
        assignee: nobody,
        reporter: Label {
            id: id("r"),
            name: Some("Reporter".to_owned()),
        },
        legacy_keys: None,
        body: String::new(),
        relations: Default::default(),
        conflicts: vec![],
        created_at: CREATED.try_into().unwrap(),
        updated_at: UPDATED.try_into().unwrap(),
    }
}

pub fn project(key: &str, id_prefix: &str) -> ProjectView {
    ProjectView {
        id: id(id_prefix),
        key: key.parse().unwrap(),
        name: "Application".parse().unwrap(),
        description: None,
        when_to_read: None,
        status: None,
        body: String::new(),
        conflicts: vec![],
        created_at: CREATED.try_into().unwrap(),
        updated_at: UPDATED.try_into().unwrap(),
    }
}

pub fn store_view(tasks: Vec<TaskView>, projects: Vec<ProjectView>) -> StoreView {
    StoreView {
        tasks,
        projects,
        min_key_length: Default::default(),
        tips: Tips {
            identities: None,
            tasks: Some([0x11; 20].into()),
            projects: None,
        },
    }
}

/// A repository and the task directory in its working tree.
pub struct Checkout {
    pub fixture: Fixture,
    pub root: PathBuf,
    pub task_files: TaskDirectory,
}

impl Checkout {
    pub fn plain_git() -> Self {
        let fixture = Fixture::new();
        let root = fixture.git_repo("repo");
        Self::of(fixture, root)
    }

    pub fn of(fixture: Fixture, root: PathBuf) -> Self {
        let task_files = TaskDirectory::for_working_tree(&trail_repository::open(&root).unwrap());
        Checkout {
            fixture,
            root,
            task_files,
        }
    }

    pub fn tasks_dir(&self) -> PathBuf {
        self.root.join(".trail/tasks")
    }

    pub fn read_file(&self, relative: &str) -> String {
        fs::read_to_string(self.tasks_dir().join(relative)).unwrap()
    }

    pub fn exists(&self, relative: &str) -> bool {
        self.tasks_dir().join(relative).exists()
    }

    pub fn manifest_file(&self) -> ManifestFile {
        let location = trail_repository::open(&self.root).unwrap();
        ManifestFile::for_working_tree(location.common_dir(), location.work_tree().unwrap())
    }

    pub fn manifest(&self) -> Option<Manifest> {
        self.manifest_file().load().unwrap()
    }

    /// Open the task directory again as the next command would.
    pub fn restart(&mut self) {
        self.task_files =
            TaskDirectory::for_working_tree(&trail_repository::open(&self.root).unwrap());
    }

    /// Writes as a command does that found no hand edit, and returns the files
    /// saved aside.
    pub fn write(&mut self, view: &StoreView) -> Vec<RejectedEdit> {
        self.task_files.check_unchanged(None).unwrap();
        self.task_files.write(view, Vec::new()).unwrap()
    }

    /// Writes after a scan that rejected the file at `relative`.
    pub fn reject(&mut self, view: &StoreView, relative: &str) -> Vec<RejectedEdit> {
        let file = EditedFile {
            relative: relative.to_owned(),
            entity: self.manifest().unwrap().files[relative].entity,
            bytes: fs::read(self.tasks_dir().join(relative)).unwrap(),
            base: None,
        };
        let checked = CheckedFile {
            file,
            refusal: Some(FileRefusal::MissingBase),
        };
        self.task_files.write(view, vec![checked]).unwrap()
    }
}

pub fn modified(path: &Path) -> std::time::SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}

pub fn set_modified(path: &Path, time: std::time::SystemTime) {
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}
