use std::fs;

use trail_opindex::{Recorder, SaveError};
use trail_testkit::merge_commit;

use crate::support::{History, body, open};

fn read(history: &History) -> String {
    fs::read_to_string(history.index_path()).unwrap()
}

/// The lines of the index that record `commit` as one that introduced something
/// or that it knows.
fn lines_about(index: &str, commit: &str) -> usize {
    index
        .lines()
        .filter(|line| line.split(' ').any(|word| word == commit))
        .count()
}

#[test]
fn the_index_saves_what_it_walked_and_does_not_walk_it_again() {
    let history = History::new();
    let task = history.create().entity();
    history.change(task, &["a"]);

    history.index();
    let saved = read(&history);
    history.index();

    assert!(saved.starts_with("trail-opindex 2\n"), "{saved}");
    assert!(
        lines_about(&saved, &history.tip().to_string()) > 0,
        "{saved}"
    );
    assert_eq!(read(&history), saved);
}

/// What the index holds when it is built from the refs alone.
fn rebuilt(history: &History) -> String {
    let saved = read(history);
    fs::remove_file(history.index_path()).unwrap();
    history.index();
    let rebuilt = read(history);
    fs::write(history.index_path(), saved).unwrap();
    rebuilt
}

#[test]
fn a_ref_that_was_rewritten_rebuilds_the_index_from_the_refs() {
    let history = History::new();
    let task = history.create().entity();
    let base = history.tip();
    history.change(task, &["abandoned"]);
    let abandoned = history.tip().to_string();
    history.index();
    history.reset(base);
    history.change(task, &["kept"]);

    history.index();

    assert_eq!(lines_about(&read(&history), &abandoned), 0);
    assert_eq!(read(&history), rebuilt(&history));
}

#[test]
fn a_history_index_from_before_replacements_were_ignored_is_rebuilt() {
    let history = History::new();
    history.create();
    fs::write(history.index_path(), "trail-opindex 1\n").unwrap();

    history.index();

    let index = read(&history);
    assert!(index.starts_with("trail-opindex 2\n"), "{index}");
    assert!(lines_about(&index, &history.tip().to_string()) > 0);
}

#[test]
fn a_file_that_cannot_be_read_as_this_index_is_rebuilt() {
    let history = History::new();
    let task = history.create().entity();
    history.change(task, &["a"]);
    history.index();
    let saved = read(&history);
    let damaged = [
        // A torn append, a flipped byte, a newer format, and another file.
        saved[..saved.len() - 20].to_owned(),
        saved.replacen("\nC ", "\nC 0", 1),
        saved.replacen("trail-opindex 2", "trail-opindex 3", 1),
        "garbage".to_owned(),
    ];

    for bytes in damaged {
        fs::write(history.index_path(), &bytes).unwrap();

        history.index();

        assert_eq!(read(&history), saved, "after {bytes:?}");
    }
}

#[test]
fn a_signed_index_with_extra_words_in_fixed_rows_is_rebuilt() {
    let history = History::new();
    history.create();
    history.index();
    let saved = read(&history);
    let (header, block) = saved.split_once('\n').unwrap();
    let (rows, _) = block.rsplit_once("E ").unwrap();
    let tip = history.tip();

    for kind in ['I', 'T'] {
        let mut bad = String::new();
        let mut changed = false;
        for row in rows.lines() {
            bad.push_str(row);
            if row.starts_with(kind) && !changed {
                bad.push_str(&format!(" {tip}"));
                changed = true;
            }
            bad.push('\n');
        }
        assert!(changed);
        let hash = blake3::hash(bad.as_bytes()).to_hex();
        fs::write(history.index_path(), format!("{header}\n{bad}E {hash}\n")).unwrap();

        history.index();

        assert_eq!(
            read(&history),
            saved,
            "after signed {kind} row with an extra word"
        );
    }
}

#[test]
fn a_movement_of_a_ref_is_walked_and_saved_as_it_happens() {
    let history = History::new();
    // Adopted: the index has never seen the ref.
    let mut index = history.index();
    let task = history.create().entity();
    index.moved(&history.store, history.tip()).unwrap();
    // Moved forward by two commits at once.
    history.change(task, &["a"]);
    let between = history.tip().to_string();
    history.change(task, &["b"]);

    index.moved(&history.store, history.tip()).unwrap();

    let saved = read(&history);
    assert!(lines_about(&saved, &between) > 0, "{saved}");
    history.index();
    assert_eq!(read(&history), saved);
}

#[test]
fn a_movement_that_leaves_the_indexed_commit_behind_rebuilds_the_index() {
    let history = History::new();
    let task = history.create().entity();
    let base = history.tip();
    history.change(task, &["abandoned"]);
    let abandoned = history.tip().to_string();
    let mut index = history.index();
    history.reset(base);
    history.change(task, &["kept"]);

    index.moved(&history.store, history.tip()).unwrap();

    assert_eq!(lines_about(&read(&history), &abandoned), 0);
    assert_eq!(read(&history), rebuilt(&history));
}

#[test]
fn a_clean_merge_introduces_nothing() {
    let history = History::new();
    let task = history.create().entity();
    let base = history.tip();
    history.change(task, &["left"]);
    let left = history.tip();
    history.reset(base);
    history.change(task, &["right"]);

    let merge = merge_commit(|| open(&history.repository), left, &[]);
    history.index();

    let introductions = read(&history)
        .lines()
        .filter(|line| line.starts_with("I ") && line.ends_with(&merge.to_string()))
        .count();
    assert_eq!(introductions, 0);
    assert!(lines_about(&read(&history), &merge.to_string()) > 0);
}

/// A clone's first write records itself before anything loaded the index, on
/// top of a history that the file lacks.
#[test]
fn a_write_recorded_on_top_of_commits_the_file_lacks_is_taken_in_once() {
    let history = History::new();
    let task = history.create().entity();
    history.change(task, &["unrecorded"]);
    let mut recorder = Recorder::new(history.index_path(), |error: &SaveError| panic!("{error}"));
    history.write(Some(task), &[body("recorded")], &mut recorder);

    history.index();

    let saved = read(&history);
    assert_eq!(saved, rebuilt(&history));
    history.index();
    assert_eq!(read(&history), saved);
}
