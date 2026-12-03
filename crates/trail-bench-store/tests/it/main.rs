use std::{fs, path::Path};

use trail_backend_gix::Git;
use trail_fsync::Durability;
use trail_jcs::Value;
use trail_log::Log;
use trail_op::{EntityType, Form, OpKind};
use trail_payload::Payload;
use trail_store::{Store, StoredLog};
use trail_testkit::Fixture;

fn build(fixture: &Fixture, repo: &Path, count: &str, seed: &str, rows: &str) -> String {
    let distribution = fixture.root().join("distribution.csv");
    fs::write(
        &distribution,
        format!("field_changes,body_changes,body_bytes\n{rows}"),
    )
    .unwrap();
    let output = fixture
        .command(env!("CARGO_BIN_EXE_trail-bench-store"), fixture.root())
        .arg(repo)
        .args([count, seed])
        .arg(distribution)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

#[test]
fn missing_arguments_name_the_benchmark_command() {
    let fixture = Fixture::new();
    let output = fixture
        .command(env!("CARGO_BIN_EXE_trail-bench-store"), fixture.root())
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains(
            "usage: trail-bench-store NEW_REPOSITORY TASK_COUNT SEED E4_DISTRIBUTION_CSV"
        ),
        "{stderr}"
    );
}

#[test]
fn builds_task_logs_with_the_sampled_field_and_body_operation_counts() {
    let fixture = Fixture::new();
    let repo = fixture.root().join("repo");
    // Row from task-storage-spike/revalidation/experiments/e4-read-path/data/op-distribution.csv.
    build(&fixture, &repo, "3", "1", "3,1,797\n");

    let logs = task_logs(&repo);
    assert_eq!(logs.len(), 3);
    for log in logs {
        let kinds: Vec<_> = log
            .records
            .iter()
            .map(|record| match record.form() {
                Form::Understood(operation) => operation.kind.clone(),
                Form::NotUnderstood(_) => panic!("benchmark operation must be understood"),
            })
            .collect();
        use OpKind::*;
        assert_eq!(
            kinds,
            [Create, SetBody, SetField, SetField, SetField, SetBody]
        );
    }
}

#[test]
fn writes_task_files_and_prints_a_task_id_for_the_timing_commands() {
    let fixture = Fixture::new();
    let repo = fixture.root().join("repo");
    let probe = build(&fixture, &repo, "3", "1", "3,1,797\n");

    let tasks = fs::read_dir(repo.join(".trail/tasks/BENCH")).unwrap();
    assert_eq!(
        tasks
            .filter(|entry| entry.as_ref().unwrap().file_name() != "PROJECT.md")
            .count(),
        3
    );
    let checked = trail_repo_check::check(trail_discover::discover(&repo).unwrap()).unwrap();
    let task_files = trail_files::TaskDirectory::for_working_tree(checked.location());
    let (mut session, _) = trail_commands_git::open(checked, task_files, |_| {}, |_| {}).unwrap();
    let task = session.task_show(&probe.parse().unwrap()).unwrap();
    assert_eq!(task.id.to_string(), probe);
    assert_eq!(task.body.len(), 797);
}

#[test]
fn leaves_the_finished_store_configured_for_full_durability() {
    let fixture = Fixture::new();
    let repo = fixture.root().join("repo");
    build(&fixture, &repo, "1", "1", "3,1,797\n");

    let checked = trail_repo_check::check(trail_discover::discover(&repo).unwrap()).unwrap();
    assert_eq!(
        trail_git_config::read(&checked).unwrap().durability,
        Durability::Full
    );
}

fn task_logs(repo: &Path) -> Vec<StoredLog> {
    let checked = trail_repo_check::check(trail_discover::discover(repo).unwrap()).unwrap();
    let store = Store::open(Git::open(&checked, Durability::Off).unwrap()).unwrap();
    store.snapshot(EntityType::Task).unwrap().logs().unwrap()
}

#[test]
fn seeds_reproduce_different_sequences_of_e4_rows() {
    let fixture = Fixture::new();
    let title = "title".parse().unwrap();
    for (seed, expected) in [("1", [6, 6, 6, 4, 4]), ("2", [6, 6, 6, 6, 4])] {
        let repo = fixture.root().join(seed);
        // Rows from task-storage-spike/revalidation/experiments/e4-read-path/data/op-distribution.csv.
        build(&fixture, &repo, "5", seed, "2,0,1213\n3,1,797\n");
        let mut counts = Vec::new();
        for stored in task_logs(&repo) {
            let log = Log::new(&stored.entity_type, stored.records).unwrap();
            let (_, Payload::Create(create)) = log.entries()[0].understood().unwrap() else {
                panic!("expected a create operation");
            };
            let Value::String(title) = &create.fields[&title] else {
                panic!("expected a task title");
            };
            counts.push((title.clone(), log.entries().len()));
        }
        counts.sort();
        let counts: Vec<_> = counts.into_iter().map(|(_, count)| count).collect();
        assert_eq!(counts, expected);
    }
}
