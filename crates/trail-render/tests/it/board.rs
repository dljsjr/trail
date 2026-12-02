use std::fs;

use trail_board::Error;
use trail_board_git::GitBoard;
use trail_render::Renderer;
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

fn board(fixture: &Fixture, root: &std::path::Path) -> GitBoard<Renderer> {
    fixture.git(root, &["config", "--local", "user.name", "Test User"]);
    fixture.git(
        root,
        &["config", "--local", "user.email", "test@example.com"],
    );
    let location = trail_discover::discover(root).unwrap();
    let renderer = Renderer::for_working_tree(&location);
    let checked = trail_repo_check::check(location).unwrap();
    trail_board_git::init(checked, Default::default(), renderer, |_| {}, |_| {})
        .unwrap()
        .0
}

#[test]
fn a_board_keeps_a_bad_edit_but_still_writes_other_tasks() {
    let fixture = Fixture::new();
    let root = fixture.git_repo("repo");
    let mut board = board(&fixture, &root);
    let app = "APP".parse().unwrap();
    let project = trail_project::Draft::new(
        "APP".parse().unwrap(),
        "App".parse().unwrap(),
        None,
        None,
        None,
    );
    board.project_create(project).unwrap();
    let task = board.task_create(&app, None, draft("First")).unwrap();
    let page = root.join(format!(".trail/tasks/APP/{}.md", task.key));
    assert!(fs::read_to_string(&page).unwrap().contains("title: First"));
    assert!(root.join(".trail/tasks/APP/PROJECT.md").exists());

    fs::write(&page, "hand edit\n").unwrap();

    board.task_create(&app, None, draft("Second")).unwrap();
    let refused = board.task_reopen(&task.key.parse().unwrap()).unwrap_err();
    assert!(matches!(refused, Error::HeldEdit { .. }));
    let read = board.task_show(&task.key.parse().unwrap()).unwrap_err();
    assert!(matches!(read, Error::HeldEdit { .. }));
    assert_eq!(fs::read_to_string(&page).unwrap(), "hand edit\n");
}
