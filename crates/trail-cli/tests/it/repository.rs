use std::{fs, path::Path};

use crate::{Run, Trail};

/// Runs `trail` in `directory` with the environment variables `env` set.
fn run_with(trail: &Trail, directory: &Path, env: &[(&str, &Path)], args: &[&str]) -> Run {
    let mut command = trail
        .fixture
        .command(env!("CARGO_BIN_EXE_trail"), directory);
    command.envs(env.iter().copied()).args(args);
    Run::of(command)
}

#[test]
fn git_dir_names_the_repository_from_anywhere() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);

    let run = run_with(
        &trail,
        trail.fixture.root(),
        &[("GIT_DIR", &trail.dir.join(".git"))],
        &["project", "list"],
    );

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(run.stdout, "APP  App\n");
}

#[test]
fn a_relative_git_dir_starts_at_the_directory_option() {
    let trail = Trail::initialized();

    let run = run_with(
        &trail,
        trail.fixture.root(),
        &[("GIT_DIR", Path::new(".git"))],
        &["-C", "repo", "project", "list"],
    );

    assert_eq!(run.code, 0, "{}", run.stderr);
}

#[test]
fn git_work_tree_override_does_not_create_task_files() {
    let trail = Trail::initialized();
    let tree = trail.fixture.root().join("tree");
    fs::create_dir(&tree).unwrap();
    let git_dir = trail.dir.join(".git");

    let run = run_with(
        &trail,
        trail.fixture.root(),
        &[("GIT_DIR", &git_dir), ("GIT_WORK_TREE", &tree)],
        &["project", "create", "APP", "--name", "App"],
    );

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(trail.json(&["project", "show", "APP"])["name"], "App");
    assert!(!tree.join(".trail").exists());
    assert!(!trail.dir.join(".trail").exists());
}

#[test]
fn a_git_dir_that_is_no_repository_is_refused_by_name() {
    let trail = Trail::default();
    let missing = trail.fixture.root().join("missing");

    let run = run_with(
        &trail,
        &trail.dir,
        &[("GIT_DIR", &missing)],
        &["project", "list"],
    );

    assert_eq!(run.code, 1);
    assert!(
        run.stderr.starts_with(&format!(
            "Error: `GIT_DIR` doesn't name a Git repository: {}\n",
            missing.display()
        )),
        "{}",
        run.stderr
    );
}

#[test]
fn git_ceiling_directories_end_the_search_for_a_repository() {
    let trail = Trail::initialized();
    let below = trail.dir.join("a/b");
    fs::create_dir_all(&below).unwrap();

    let stopped = run_with(
        &trail,
        &below,
        &[("GIT_CEILING_DIRECTORIES", &trail.dir.join("a"))],
        &["project", "list"],
    );
    let unrelated = run_with(
        &trail,
        &below,
        &[("GIT_CEILING_DIRECTORIES", Path::new("/nowhere"))],
        &["project", "list"],
    );

    assert_eq!(stopped.code, 1);
    assert_eq!(
        stopped.stderr,
        format!("Error: Not in a Git repository: {}\n", below.display())
    );
    assert_eq!(unrelated.code, 0, "{}", unrelated.stderr);
}

#[test]
fn a_ceiling_directory_is_not_searched_from_below_but_is_from_itself() {
    let trail = Trail::initialized();
    let below = trail.dir.join("a");
    fs::create_dir(&below).unwrap();
    let ceiling: &[(&str, &Path)] = &[("GIT_CEILING_DIRECTORIES", &trail.dir)];

    let from_below = run_with(&trail, &below, ceiling, &["project", "list"]);
    let from_itself = run_with(&trail, &trail.dir, ceiling, &["project", "list"]);

    assert_eq!(from_below.code, 1, "{}", from_below.stdout);
    assert_eq!(
        from_below.stderr,
        format!("Error: Not in a Git repository: {}\n", below.display())
    );
    assert_eq!(from_itself.code, 0, "{}", from_itself.stderr);
}

#[test]
fn a_git_file_above_a_ceiling_directory_is_not_looked_at() {
    let trail = Trail::default();
    let outer = trail.fixture.root().join("outer");
    let below = outer.join("a/b");
    fs::create_dir_all(&below).unwrap();
    fs::write(outer.join(".git"), "gitdir: /nowhere\n").unwrap();

    let run = run_with(
        &trail,
        &below,
        &[("GIT_CEILING_DIRECTORIES", &outer.join("a"))],
        &["project", "list"],
    );

    assert_eq!(
        run.stderr,
        format!("Error: Not in a Git repository: {}\n", below.display())
    );
}

#[test]
fn a_git_file_that_leads_nowhere_is_refused_and_the_repository_around_it_is_left_alone() {
    let trail = Trail::initialized();
    let inner = trail.dir.join("linked");
    fs::create_dir(&inner).unwrap();
    fs::write(inner.join(".git"), "gitdir: /nowhere\n").unwrap();

    let run = trail.run_in(&inner, &["project", "create", "APP", "--name", "App"]);

    assert_eq!(run.code, 1, "{}", run.stdout);
    assert_eq!(
        run.stderr,
        format!(
            "Error: The `.git` file doesn't lead to a Git repository: {}\n",
            inner.join(".git").display()
        )
    );
    assert_eq!(trail.ok(&["project", "list"]), "No projects found.\n");
}
