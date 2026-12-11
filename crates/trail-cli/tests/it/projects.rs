use serde_json::json;
use trail_id::EntityId;
use trail_nonce::Nonce;
use trail_op::{Author, EntityType, OpKind, Operation, OperationData, Origin, Record, Subject};
use trail_store::Store;
use trail_testkit::append_records;

use crate::{Run, Trail, cache_refresh::HiddenObject};

const CREATE: [&str; 9] = [
    "project",
    "create",
    "APP",
    "--name",
    "App",
    "--description",
    "Test project",
    "--when-to-read",
    "Tests",
];

#[test]
fn project_create_prints_the_project() {
    let trail = Trail::initialized();

    let stdout = trail.ok(&CREATE);

    assert!(stdout.starts_with("APP: App\nDescription:  Test project\nWhen to read: Tests\n"));
}

#[test]
fn project_create_prints_the_project_in_json() {
    let trail = Trail::initialized();

    let project = trail.json(&CREATE);

    assert_eq!(project["key"], "APP");
    assert_eq!(project["name"], "App");
    assert_eq!(project["description"], "Test project");
    assert_eq!(project["when_to_read"], "Tests");
}

#[test]
fn project_list_and_show_read_what_create_wrote() {
    let trail = Trail::initialized();
    assert_eq!(trail.ok(&["project", "list"]), "No projects found.\n");
    trail.ok(&["project", "create", "BUG", "--name", "Bugs"]);
    trail.ok(&CREATE);

    assert_eq!(
        trail.ok(&["project", "list"]),
        "APP  App - Test project\nBUG  Bugs\n"
    );
    assert!(
        trail
            .ok(&["project", "show", "BUG"])
            .starts_with("BUG: Bugs\n")
    );
    let listed = trail.json(&["project", "list"]);
    let keys: Vec<_> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["key"].clone())
        .collect();
    assert_eq!(keys, [json!("APP"), json!("BUG")]);
    assert_eq!(trail.json(&["project", "show", "APP"])["name"], "App");
}

#[test]
fn project_update_changes_display_keys_without_writing_tasks() {
    let trail = Trail::initialized();
    let project = trail.json(&CREATE);
    let parent = trail.json(&["task", "create", "-p", "APP", "-t", "Parent"]);
    let subtask = trail.json(&[
        "task",
        "create",
        "-p",
        "APP",
        "-t",
        "Child",
        "--parent",
        parent["key"].as_str().unwrap(),
    ]);
    let task_tree = trail.git(&["rev-parse", "refs/trail/data:task"]);

    let updated = trail.json(&[
        "project", "update", "APP", "--key", "CORE", "--name", "Core app",
    ]);

    assert_eq!(updated, trail.json(&["project", "show", "CORE"]));
    assert_eq!(updated["id"], project["id"]);
    assert_eq!(updated["key"], "CORE");
    assert_eq!(updated["name"], "Core app");
    assert_eq!(updated["description"], project["description"]);
    assert_eq!(updated["when_to_read"], project["when_to_read"]);
    for previous in [parent, subtask] {
        let old_key = previous["key"].as_str().unwrap();
        let key = format!("CORE-{}", old_key.strip_prefix("APP-").unwrap());
        let current = trail.json(&["task", "show", &key]);
        assert_eq!(current["key"], key);
        assert_eq!(current["id"], previous["id"]);
        assert_eq!(current["project"], "CORE");
    }
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data:task"]), task_tree);
    let store = Store::open(trail.backend()).unwrap();
    let id = project["id"].as_str().unwrap().parse().unwrap();
    let log = store
        .snapshot()
        .unwrap()
        .log(EntityType::Project, id)
        .unwrap()
        .unwrap();
    let mut set: Vec<_> = log
        .records()
        .iter()
        .skip(1)
        .map(|record| {
            assert_eq!(record.operation().kind(), &OpKind::SetField);
            let value: serde_json::Value = serde_json::from_slice(record.as_bytes()).unwrap();
            value["payload"]["field"].as_str().unwrap().to_owned()
        })
        .collect();
    set.sort_unstable();
    assert_eq!(set, ["key", "name"]);
}

#[test]
fn project_update_refuses_a_taken_key_without_changing_the_name() {
    let trail = Trail::initialized();
    trail.ok(&CREATE);
    trail.ok(&["project", "create", "LIB", "--name", "Library"]);
    let before = trail.git(&["rev-parse", "refs/trail/data"]);

    let result = trail.run(&[
        "-f", "json", "project", "update", "APP", "--key", "LIB", "--name", "Renamed",
    ]);

    assert_eq!(result.code, 1, "{}", result.stderr);
    assert_eq!(result.stderr, "Error: Project `LIB` already exists\n");
    assert!(result.stdout.is_empty());
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
}

#[test]
fn text_project_list_does_not_read_bodies() {
    let trail = Trail::initialized();
    trail.ok(&CREATE);
    let expected = trail.ok(&["project", "list"]);
    let path = trail.dir.join(".git/trail/cache/bodies");
    let mut bodies = std::fs::read(&path).unwrap();
    *bodies.last_mut().unwrap() ^= 1;
    std::fs::write(path, bodies).unwrap();
    let tree = trail.git(&["rev-parse", "refs/trail/data:project"]);
    let _hidden = HiddenObject::by_id(&trail, &tree);

    assert_eq!(trail.ok(&["project", "list"]), expected);
    let json = trail.run(&["-f", "json", "project", "list"]);
    assert_eq!(json.code, 1);
    assert!(json.stdout.is_empty());
    assert!(
        json.stderr.contains("Couldn't read Git tree"),
        "{}",
        json.stderr
    );
}

#[test]
fn project_commands_do_not_open_the_task_directory() {
    let trail = Trail::initialized();
    trail.ok(&CREATE);
    trail.ok(&["task", "create", "-p", "APP", "-t", "Not a project"]);
    let commands: [&[&str]; 5] = [
        &["project", "list"],
        &["project", "show", "APP"],
        &["-f", "json", "project", "list"],
        &["-f", "json", "project", "show", "APP"],
        &CREATE,
    ];
    let run = |args: &[&str]| {
        let Run {
            code,
            stdout,
            stderr,
        } = trail.run(args);
        (code, stdout, stderr)
    };
    let intact = commands.map(run);
    let task_tree = trail.git(&["rev-parse", "refs/trail/data:task"]);
    let _hidden = HiddenObject::by_id(&trail, &task_tree);

    assert_eq!(commands.map(run), intact);
    let created = run(&["project", "create", "NEW", "--name", "New project"]);
    assert_eq!(created.0, 0, "{}", created.2);
    assert_eq!(created.2, "");
    assert_eq!(created, run(&["project", "show", "NEW"]));
    assert!(trail.ok(&["task", "list"]).contains("Not a project"));
    std::fs::remove_file(trail.dir.join(".git/trail/cache/root")).unwrap();
    let tasks = run(&["task", "list"]);
    assert_eq!(tasks.0, 1);
    assert!(tasks.1.is_empty());
    assert_eq!(
        tasks.2,
        format!(
            "Error: Couldn't read Git tree {task_tree}\nCaused by: An object with id {task_tree} could not be found\n"
        )
    );
}

#[test]
fn an_open_project_conflict_does_not_change_the_shown_projection() {
    let ours = Trail::initialized();
    let created = ours.json(&CREATE);
    let project = created["id"].as_str().unwrap().parse().unwrap();
    let author = ours.git(&["config", "trail.identity"]).parse().unwrap();
    let remote = ours.fixture.bare_repo("remote");
    ours.git(&["remote", "add", "origin", remote.to_str().unwrap()]);
    ours.ok(&["sync", "--push"]);
    let theirs = Trail::default();
    theirs.git(&["remote", "add", "origin", remote.to_str().unwrap()]);
    theirs.ok(&["sync"]);

    let ours_op = set_project_name(project, author, "Our project");
    let theirs_op = set_project_name(project, author, "Their project");
    let shown = if ours_op.id() > theirs_op.id() {
        &ours
    } else {
        &theirs
    };
    append_records(|| ours.backend(), &[ours_op]);
    append_records(|| theirs.backend(), &[theirs_op]);
    let commands: [&[&str]; 4] = [
        &["project", "show", "APP"],
        &["project", "list"],
        &["-f", "json", "project", "show", "APP"],
        &["-f", "json", "project", "list"],
    ];
    let without_conflict = commands.map(|args| shown.ok(args));
    theirs.ok(&["sync", "--push"]);
    ours.ok(&["sync"]);

    let store = Store::open(ours.backend()).unwrap();
    let merged = store
        .snapshot()
        .unwrap()
        .log(EntityType::Project, project)
        .unwrap()
        .unwrap();
    assert_eq!(
        merged.records().iter().last().unwrap().operation().kind(),
        &OpKind::Conflict,
    );
    assert_eq!(commands.map(|args| ours.ok(args)), without_conflict);
}

fn set_project_name(project: EntityId, author: EntityId, name: &str) -> Record {
    Operation::new(
        EntityType::Project,
        OpKind::SetField,
        Subject::Change(project),
        Origin::Command {
            nonce: Nonce::generate().unwrap(),
            author: Author::Identity(author),
        },
        OperationData {
            lamport: 2_u64.try_into().unwrap(),
            ts: trail_op::Timestamp::EPOCH,
            resolves: Default::default(),
            payload: trail_payload::encode_set_field(
                trail_schema::fields::NAME,
                trail_jcs::Value::String(name.to_owned()),
            )
            .unwrap(),
        },
    )
    .unwrap()
    .encode()
    .unwrap()
}
