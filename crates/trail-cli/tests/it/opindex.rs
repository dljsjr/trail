use crate::Trail;

#[test]
fn every_write_is_recorded_in_the_index_of_the_repository() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);

    trail.ok(&["task", "create", "-p", "APP", "-t", "First"]);

    let index = std::fs::read_to_string(trail.dir.join(".git/trail/opindex")).unwrap();
    for name in trail.git(&["rev-list", "refs/trail/data"]).lines() {
        let tip = name;
        assert!(
            index
                .lines()
                .any(|line| line.starts_with(&format!("C {tip}"))),
            "{name}: {index}"
        );
    }
}

#[test]
fn an_index_that_cannot_be_saved_is_a_warning_and_the_write_goes_on() {
    let trail = Trail::initialized();
    let index = trail.dir.join(".git/trail/opindex");
    std::fs::remove_file(&index).unwrap();
    std::fs::create_dir_all(&index).unwrap();

    let run = trail.run(&["project", "create", "APP", "--name", "App"]);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.starts_with("APP: App\n"), "{}", run.stdout);
    let index = index.canonicalize().unwrap();
    let warning = format!(
        "Warning: Couldn't save Trail's local history index: {}\nCaused by: ",
        index.display()
    );
    assert!(run.stderr.starts_with(&warning), "{}", run.stderr);
    assert_eq!(run.stderr.matches("Warning:").count(), 1, "{}", run.stderr);
}
