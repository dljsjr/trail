use std::fs;

use crate::Trail;

#[test]
fn export_writes_the_same_markdown_without_replacing_an_existing_snapshot() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let task = trail.json(&["task", "create", "-p", "APP", "-t", "One task"]);
    let key = task["key"].as_str().unwrap();
    trail.ok(&["project", "create", "OPS", "--name", "Operations"]);
    let peer = trail.json(&[
        "task",
        "create",
        "-p",
        "OPS",
        "-t",
        "Peer task",
        "--related",
        key,
    ]);
    let peer_key = peer["key"].as_str().unwrap();

    trail.ok(&["md", "export", "snapshot"]);
    let snapshot = trail.dir.join("snapshot");
    assert_eq!(fs::read_dir(&snapshot).unwrap().count(), 2);
    for key in [key, peer_key] {
        let file = snapshot.join(format!("{key}.md"));
        let text = trail.ok(&["md", "show", key]);
        assert_eq!(fs::read(file).unwrap(), text.as_bytes());
    }

    let file = snapshot.join(format!("{key}.md"));
    let marker = b"Notes added after export\n";
    fs::write(&file, marker).unwrap();
    let refused = trail.run(&["md", "export", "snapshot"]);
    assert_eq!(refused.code, 1);
    assert!(refused.stdout.is_empty(), "{}", refused.stdout);
    assert!(refused.stderr.contains("snapshot"), "{}", refused.stderr);
    assert_eq!(fs::read(&file).unwrap(), marker);
}

#[test]
fn export_refuses_an_existing_empty_directory() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    trail.ok(&["task", "create", "-p", "APP", "-t", "One task"]);
    let destination = trail.dir.join("empty");
    fs::create_dir(&destination).unwrap();

    let refused = trail.run(&["md", "export", "empty"]);

    assert_eq!(refused.code, 1);
    assert!(refused.stderr.contains("empty"), "{}", refused.stderr);
    assert_eq!(fs::read_dir(destination).unwrap().count(), 0);
}
