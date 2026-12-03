use std::path::Path;

use trail_commands_git::{init, open};
use trail_repo_check::Checked;
use trail_task::Draft;
use trail_testkit::Fixture;

fn project(key: &str) -> trail_project::Draft {
    trail_project::Draft::new(key.parse().unwrap(), key.parse().unwrap(), None, None, None)
}

fn checked(path: &Path) -> Checked {
    trail_repo_check::check(trail_discover::discover(path).unwrap()).unwrap()
}

#[test]
fn bootstraps_and_reuses_a_durable_clone_identity_in_git() {
    const CHILD: &str = "TRAIL_TEST_GIT_SESSION_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let path = Path::new(".");
        let (mut session, warning) =
            init(checked(path), Default::default(), (), |_| {}, |_| {}).unwrap();
        assert!(warning.is_none());
        assert!(
            trail_git_config::read(&checked(path))
                .unwrap()
                .identity
                .is_none()
        );

        session.project_create(project("APP")).unwrap();
        let identity = trail_git_config::read(&checked(path))
            .unwrap()
            .identity
            .unwrap();
        let (mut reopened, _) = open(checked(path), (), |_| {}, |_| {}).unwrap();
        let task = reopened
            .task_create(
                &"APP".parse().unwrap(),
                None,
                Draft {
                    title: "First task".parse().unwrap(),
                    kind: None,
                    priority: None,
                    body: None,
                },
            )
            .unwrap();
        assert_eq!(task.reporter.unwrap().id, identity);
        assert_eq!(
            trail_git_config::read(&checked(path)).unwrap().identity,
            Some(identity)
        );
        return;
    }

    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    fixture.git(
        &path,
        &["config", "--local", "user.name", "Integration Author"],
    );
    fixture.git(
        &path,
        &["config", "--local", "user.email", "author@example.com"],
    );
    let status = fixture.git(&path, &["status", "--porcelain"]).stdout;
    let result = fixture
        .command(std::env::current_exe().unwrap(), &path)
        .args([
            "--exact",
            "bootstraps_and_reuses_a_durable_clone_identity_in_git",
        ])
        .env(CHILD, "1")
        .output()
        .unwrap();

    assert!(
        result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        fixture
            .git(&path, &["rev-list", "--count", "refs/trail/identities"])
            .stdout,
        b"1\n"
    );
    assert_eq!(
        fixture
            .git(
                &path,
                &["show", "-s", "--format=%an <%ae>", "refs/trail/tasks"]
            )
            .stdout,
        b"Integration Author <author@example.com>\n"
    );
    assert_eq!(
        fixture.git(&path, &["status", "--porcelain"]).stdout,
        status
    );
}
