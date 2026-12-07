use std::{fs, path::PathBuf};

use serde_json::Value;

use crate::Trail;

const DATA: &str = "refs/trail/data";

struct HiddenChunk {
    object: PathBuf,
    hidden: PathBuf,
}

impl HiddenChunk {
    fn new(trail: &Trail, entity: &str) -> Self {
        let needle = format!("/{entity}/");
        let entries = trail.git(&["ls-tree", "-r", "--format=%(objectname)%x09%(path)", DATA]);
        let chunks: Vec<_> = entries
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .filter(|(_, path)| path.contains(&needle))
            .map(|(id, _)| id)
            .collect();
        let [id] = chunks.as_slice() else {
            panic!("expected a single log part for {entity}: {chunks:?}");
        };
        let path = format!("objects/{}/{}", &id[..2], &id[2..]);
        let object =
            PathBuf::from(trail.git(&["rev-parse", "--path-format=absolute", "--git-path", &path]));
        let hidden = trail.fixture.root().join("hidden-chunk");
        fs::rename(&object, &hidden).unwrap();
        Self { object, hidden }
    }
}

impl Drop for HiddenChunk {
    fn drop(&mut self) {
        fs::rename(&self.hidden, &self.object).unwrap();
    }
}

#[test]
fn the_first_show_after_a_write_does_not_replay_an_unchanged_log() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let task = trail.json(&["task", "create", "-p", "APP", "-t", "Selected"]);
    let key = task["key"].as_str().unwrap();
    let other = trail.json(&["task", "create", "-p", "APP", "-t", "Unchanged"]);
    assert_eq!(trail.json(&["task", "show", key])["title"], "Selected");
    let before = trail.git(&["rev-parse", DATA]);
    trail.ok(&["task", "update", key, "--title", "Changed"]);
    let after = trail.git(&["rev-parse", DATA]);
    assert_ne!(after, before);

    // The chunk can only stop this read if it reopens a log with the same Git ID.
    let hidden = HiddenChunk::new(&trail, other["id"].as_str().unwrap());
    let run = trail.run(&["-f", "json", "task", "show", key]);
    drop(hidden);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(run.stderr, "");
    let shown = serde_json::from_str::<Value>(&run.stdout).unwrap();
    assert_eq!(shown["title"], "Changed");
    assert_eq!(trail.git(&["rev-parse", DATA]), after);
    fs::remove_dir_all(trail.dir.join(".git/trail/cache")).unwrap();
    assert_eq!(trail.json(&["task", "show", key]), shown);
}
