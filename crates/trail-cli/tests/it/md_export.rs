use std::fs;

use crate::Trail;

#[test]
fn export_writes_the_same_markdown_without_replacing_an_existing_snapshot() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let task = trail.json(&["task", "create", "-p", "APP", "-t", "One task"]);
    let key = task["key"].as_str().unwrap();
    let text = trail.ok(&["md", "show", key]);

    trail.ok(&["md", "export", "snapshot"]);
    let file = trail.dir.join("snapshot").join(format!("{key}.md"));
    assert_eq!(fs::read(&file).unwrap(), text.as_bytes());

    let marker = b"Notes added after export\n";
    fs::write(&file, marker).unwrap();
    let refused = trail.run(&["md", "export", "snapshot"]);
    assert_eq!(refused.code, 1);
    assert!(refused.stdout.is_empty(), "{}", refused.stdout);
    assert!(refused.stderr.contains("snapshot"), "{}", refused.stderr);
    assert_eq!(fs::read(&file).unwrap(), marker);
}
