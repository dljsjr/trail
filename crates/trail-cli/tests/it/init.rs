use crate::Trail;

#[test]
fn init_prepares_the_repository_and_names_it() {
    let trail = Trail::default();

    let stdout = trail.ok(&["init"]);

    assert_eq!(
        stdout,
        format!(
            "Initialized Trail in {}\n",
            trail.dir.join(".git").display()
        )
    );
}

#[test]
fn init_reports_the_repository_in_json() {
    let trail = Trail::default();

    let json = trail.json(&["init"]);

    assert_eq!(json["path"], trail.dir.join(".git").to_str().unwrap());
}

#[test]
fn c_is_relative_to_the_working_directory_and_discovery_walks_up() {
    let trail = Trail::default();
    std::fs::create_dir(trail.dir.join("sub")).unwrap();

    let run = trail.run_in(trail.fixture.root(), &["-C", "repo/sub", "init"]);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.ends_with("repo/.git\n"), "{}", run.stdout);
    trail.ok(&["project", "list"]);
}

#[test]
fn the_first_change_records_the_new_identity_in_a_plain_commit_message() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);

    let log = trail
        .fixture
        .git(&trail.dir, &["log", "--format=%s", "refs/trail/data"]);

    assert_eq!(
        String::from_utf8(log.stdout).unwrap(),
        "Create project\nInitialize Trail\n"
    );
    assert_eq!(
        trail.git(&["ls-tree", "--name-only", "refs/trail/data"]),
        "config.json\nidentity\nproject"
    );
}
