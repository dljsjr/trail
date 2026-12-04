use std::{path::Path, rc::Rc, sync::Arc};

use trail_commands_git::{Error, init, open};
use trail_recovery::{Recover, Recovery};
use trail_repository::Checked;
use trail_schema::Schema;
use trail_task::Draft;
use trail_testkit::Fixture;

fn project(key: &str) -> trail_project::Draft {
    trail_project::Draft::new(key.parse().unwrap(), key.parse().unwrap(), None, None)
}

fn checked(path: &Path) -> Checked {
    trail_repository::open(path).unwrap()
}

#[test]
fn bootstraps_and_reuses_a_durable_clone_identity_in_git() {
    const CHILD: &str = "TRAIL_TEST_GIT_SESSION_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let path = Path::new(".");
        let schema = Arc::new(Schema::format_1());
        let mut session = init(
            checked(path),
            Default::default(),
            (),
            Rc::new(()),
            Arc::clone(&schema),
        )
        .unwrap();
        assert!(
            trail_git_config::identity(&checked(path))
                .unwrap()
                .is_none()
        );

        session.project_create(project("APP")).unwrap();
        let identity = trail_git_config::identity(&checked(path)).unwrap().unwrap();
        let mut reopened = open(checked(path), (), Rc::new(()), schema).unwrap();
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
            trail_git_config::identity(&checked(path)).unwrap(),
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

#[test]
fn a_failure_has_the_class_of_the_layer_that_raised_it() {
    let bug = || trail_backend_gix::Error::Mode(0o100755);
    let [origin, fork] = ["origin", "fork"].map(|name| name.parse().unwrap());
    let wrappers = [
        Error::Backend(bug()),
        Error::Store(trail_store::Error::Backend(bug())),
        Error::Session(trail_commands::Error::Store(bug().into())),
        Error::Transport(trail_transport::Error::PushPermitMismatch {
            remote: origin,
            compared: fork,
        }),
    ];
    for error in wrappers {
        assert_eq!(error.recovery(), Some(Recovery::Bug), "{error}");
    }
}
