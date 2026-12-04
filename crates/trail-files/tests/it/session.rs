use std::fs;

use trail_commands::Error;
use trail_commands_git::GitSession;
use trail_files::TaskDirectory;
use trail_task::Draft;
use trail_testkit::Fixture;

fn draft(title: &str) -> Draft {
    Draft {
        title: title.parse().unwrap(),
        kind: None,
        priority: None,
        body: None,
    }
}

fn session(fixture: &Fixture, root: &std::path::Path) -> GitSession<TaskDirectory> {
    fixture.git(root, &["config", "--local", "user.name", "Test User"]);
    fixture.git(
        root,
        &["config", "--local", "user.email", "test@example.com"],
    );
    let location = trail_discover::discover(root).unwrap();
    let task_files = TaskDirectory::for_working_tree(&location);
    let checked = trail_repo_check::check(location).unwrap();
    trail_commands_git::init(
        checked,
        Default::default(),
        task_files,
        std::rc::Rc::new(()),
    )
    .unwrap()
}

#[test]
fn a_session_rejects_a_bad_edit_and_then_works_again() {
    let fixture = Fixture::new();
    let root = fixture.git_repo("repo");
    let mut session = session(&fixture, &root);
    let app = "APP".parse().unwrap();
    let project = trail_project::Draft::new(
        "APP".parse().unwrap(),
        "App".parse().unwrap(),
        None,
        None,
        None,
    );
    session.project_create(project).unwrap();
    let task = session.task_create(&app, None, draft("First")).unwrap();
    let path = root.join(format!(".trail/tasks/APP/{}.md", task.key));
    assert!(fs::read_to_string(&path).unwrap().contains("title: First"));
    assert!(root.join(".trail/tasks/APP/PROJECT.md").exists());

    fs::write(&path, "hand edit\n").unwrap();

    let rejected = session
        .task_create(&app, None, draft("Second"))
        .unwrap_err();
    let Error::Rejected { edits, .. } = rejected else {
        panic!("expected a rejected edit, not {rejected}");
    };
    assert_eq!(fs::read_to_string(&edits[0].saved).unwrap(), "hand edit\n");
    assert!(fs::read_to_string(&path).unwrap().contains("title: First"));
    session.task_create(&app, None, draft("Second")).unwrap();
}
