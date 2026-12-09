use std::{fs, os::unix::fs::MetadataExt};

use serde_json::Value;
use trail_testkit::Fixture;

use super::Run;

const SKILL: &str = include_str!("../../../../skills/trail/SKILL.md");

#[test]
fn prints_the_embedded_skill_without_a_repository() {
    let fixture = Fixture::new();
    let run = command(&fixture, &["skill"]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(run.stdout, SKILL);
    assert!(run.stderr.is_empty());
}

#[test]
fn installs_the_embedded_skill_in_both_global_layouts() {
    let fixture = Fixture::new();
    let run = command(
        &fixture,
        &[
            "skill",
            "install",
            "--global",
            "--agent",
            "agents",
            "--agent",
            "claude-code",
            "-f",
            "json",
        ],
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    let report: Value = serde_json::from_str(&run.stdout).unwrap();
    for (row, layout) in report["installations"]
        .as_array()
        .unwrap()
        .iter()
        .zip([".agents", ".claude"])
    {
        let directory = fixture.root().join(layout).join("skills/trail");
        assert_eq!(row["destination"], directory.to_str().unwrap());
        assert_eq!(row["outcome"], "installed");
        assert_eq!(
            fs::read_to_string(directory.join("SKILL.md")).unwrap(),
            SKILL
        );
    }
    assert_eq!(report["installations"].as_array().unwrap().len(), 2);
}

#[test]
fn a_repeat_install_uses_the_selected_directory_and_leaves_the_copy_alone() {
    let fixture = Fixture::new();
    let directory = fixture.root().join("project");
    fs::create_dir(&directory).unwrap();
    let args = [
        "-C",
        directory.to_str().unwrap(),
        "skill",
        "install",
        "-f",
        "json",
    ];
    let run = command(&fixture, &args);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let skill = directory.join(".agents/skills/trail/SKILL.md");
    let modified = fs::metadata(&skill).unwrap().modified().unwrap();
    let run = command(&fixture, &args);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let report: Value = serde_json::from_str(&run.stdout).unwrap();
    assert_eq!(report["installations"][0]["outcome"], "unchanged");
    assert_eq!(fs::read_to_string(&skill).unwrap(), SKILL);
    assert_eq!(fs::metadata(&skill).unwrap().modified().unwrap(), modified);
    assert!(!fixture.root().join(".agents").exists());
}

#[test]
fn an_edited_destination_prevents_both_installs() {
    let fixture = Fixture::new();
    let directory = fixture.root().join(".claude/skills/trail");
    fs::create_dir_all(&directory).unwrap();
    let skill = directory.join("SKILL.md");
    fs::write(&skill, "local edits\n").unwrap();
    let run = command(
        &fixture,
        &[
            "skill",
            "install",
            "--global",
            "--agent",
            "agents",
            "--agent",
            "claude-code",
        ],
    );
    assert_eq!(run.code, 1);
    assert!(run.stdout.is_empty());
    assert!(
        run.stderr.contains("modified or unmanaged skill"),
        "{}",
        run.stderr
    );
    assert_eq!(fs::read_to_string(&skill).unwrap(), "local edits\n");
    assert!(!fixture.root().join(".agents").exists());
}

#[test]
fn updates_an_unedited_managed_skill() {
    let fixture = Fixture::new();
    let directory = fixture.root().join(".agents/skills/trail");
    fs::create_dir_all(&directory).unwrap();
    let old = "# Older version\n";
    fs::write(directory.join("SKILL.md"), old).unwrap();
    fs::write(
        directory.join(".trail-skill.json"),
        serde_json::to_vec(&serde_json::json!({
            "version": 1,
            "hash": blake3::hash(old.as_bytes()).to_hex().as_str()
        }))
        .unwrap(),
    )
    .unwrap();
    let other = directory.join("local-notes.txt");
    fs::write(&other, "keep these notes\n").unwrap();
    let run = command(&fixture, &["skill", "install", "--global"]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.ends_with(": updated\n"));
    assert_eq!(
        fs::read_to_string(directory.join("SKILL.md")).unwrap(),
        SKILL
    );
    let record: Value =
        serde_json::from_slice(&fs::read(directory.join(".trail-skill.json")).unwrap()).unwrap();
    assert_eq!(
        record["hash"],
        blake3::hash(SKILL.as_bytes()).to_hex().as_str()
    );
    assert_eq!(fs::read_to_string(&other).unwrap(), "keep these notes\n");
    assert!(saved_skills(&directory).contains(&old.to_owned()));
}

#[test]
fn adopts_an_exact_unmanaged_copy_without_rewriting_the_skill() {
    let fixture = Fixture::new();
    let directory = fixture.root().join(".agents/skills/trail");
    fs::create_dir_all(&directory).unwrap();
    let skill = directory.join("SKILL.md");
    fs::write(&skill, SKILL).unwrap();
    let modified = fs::metadata(&skill).unwrap().modified().unwrap();
    let run = command(&fixture, &["skill", "install", "--global"]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(directory.join(".trail-skill.json").is_file());
    assert_eq!(fs::metadata(&skill).unwrap().modified().unwrap(), modified);
    assert_eq!(fs::read_to_string(&skill).unwrap(), SKILL);
}

#[test]
fn force_replaces_only_the_managed_files() {
    let fixture = Fixture::new();
    let directory = fixture.root().join(".agents/skills/trail");
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("SKILL.md"), "edited\n").unwrap();
    let unrelated = directory.join("notes.txt");
    fs::write(&unrelated, "keep\n").unwrap();
    let run = command(&fixture, &["skill", "install", "--global", "--force"]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.ends_with(": replaced\n"));
    assert_eq!(
        fs::read_to_string(directory.join("SKILL.md")).unwrap(),
        SKILL
    );
    assert_eq!(fs::read_to_string(unrelated).unwrap(), "keep\n");
    assert!(saved_skills(&directory).contains(&"edited\n".to_owned()));
}

#[test]
fn force_replaces_a_modified_skill_but_keeps_its_matching_install_record() {
    let fixture = Fixture::new();
    let installed = command(&fixture, &["skill", "install", "--global"]);
    assert_eq!(installed.code, 0, "{}", installed.stderr);
    let directory = fixture.root().join(".agents/skills/trail");
    let record = directory.join(".trail-skill.json");
    let inode = fs::metadata(&record).unwrap().ino();
    let skill = directory.join("SKILL.md");
    fs::write(&skill, "local edits\n").unwrap();

    let forced = command(&fixture, &["skill", "install", "--global", "--force"]);

    assert_eq!(forced.code, 0, "{}", forced.stderr);
    assert!(forced.stdout.ends_with(": replaced\n"));
    assert_eq!(fs::metadata(record).unwrap().ino(), inode);
    assert_eq!(fs::read_to_string(skill).unwrap(), SKILL);
    assert_eq!(saved_skills(&directory), ["local edits\n"]);
}

#[test]
fn force_does_not_follow_a_symlinked_skill_path() {
    let fixture = Fixture::new();
    let directory = fixture.root().join(".agents/skills/trail");
    fs::create_dir_all(&directory).unwrap();
    let target = fixture.root().join("other.md");
    fs::write(&target, "keep\n").unwrap();
    let skill = directory.join("SKILL.md");
    std::os::unix::fs::symlink(&target, &skill).unwrap();
    let run = command(&fixture, &["skill", "install", "--global", "--force"]);
    assert_eq!(run.code, 1);
    assert!(run.stderr.contains("symlink"), "{}", run.stderr);
    assert_eq!(fs::read_link(&skill).unwrap(), target);
    assert_eq!(fs::read_to_string(&target).unwrap(), "keep\n");
    assert!(!directory.join(".trail-skill.json").exists());
}

#[test]
fn a_modified_managed_skill_refuses_without_replacing_its_record() {
    let fixture = Fixture::new();
    let args = ["skill", "install", "--global"];
    let installed = command(&fixture, &args);
    assert_eq!(installed.code, 0, "{}", installed.stderr);
    let directory = fixture.root().join(".agents/skills/trail");
    let skill = directory.join("SKILL.md");
    let record = directory.join(".trail-skill.json");
    let before = fs::read(&record).unwrap();
    fs::write(&skill, "local changes\n").unwrap();
    let run = command(&fixture, &args);
    assert_eq!(run.code, 1);
    assert!(
        run.stderr.contains("modified or unmanaged skill"),
        "{}",
        run.stderr
    );
    assert_eq!(fs::read_to_string(&skill).unwrap(), "local changes\n");
    assert_eq!(fs::read(&record).unwrap(), before);
    assert!(saved_skills(&directory).is_empty());
}

fn saved_skills(directory: &std::path::Path) -> Vec<String> {
    fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".trail-skill-previous-")
        })
        .filter_map(|entry| fs::read_to_string(entry.path().join("SKILL.md.previous")).ok())
        .collect()
}

fn command(fixture: &Fixture, args: &[&str]) -> Run {
    let mut command = fixture.command(env!("CARGO_BIN_EXE_trail"), fixture.root());
    command.env("HOME", fixture.root()).args(args);
    Run::of(command)
}
