use serde_json::json;
use trail_id::EntityId;
use trail_nonce::Nonce;
use trail_op::{Author, EntityType, OpKind, Operation, OperationData, Origin, Record, Subject};
use trail_store::Store;
use trail_testkit::append_records;

use crate::Trail;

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
        merged.records.iter().last().unwrap().operation().kind(),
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
