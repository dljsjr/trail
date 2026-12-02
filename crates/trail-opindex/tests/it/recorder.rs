use std::{cell::RefCell, fs, rc::Rc};

use trail_layout::StoreRef;
use trail_opindex::{Recorder, SaveError};
use trail_store::{Movement, RefObserver};
use trail_testkit::merge_commit;

use crate::causality::order;
use crate::support::{History, TASKS, body, create, merge_made, open};

fn recorder(history: &History) -> Recorder {
    Recorder::new(history.index_path(), |error: &SaveError| panic!("{error}"))
}

fn records(index: &str) -> Vec<&str> {
    let mut records: Vec<_> = index
        .lines()
        .filter(|line| line.starts_with("C ") || line.starts_with("I "))
        .collect();
    records.sort_unstable();
    records
}

#[test]
fn what_writes_record_is_what_a_walk_of_them_finds() {
    let history = History::new();
    let mut recorder = recorder(&history);
    let task = history.write(None, &[create()], &mut recorder)[0].entity();
    history.write(Some(task), &[body("a"), body("b")], &mut recorder);
    let recorded = fs::read_to_string(history.index_path()).unwrap();

    history.index();

    // Nothing was left to walk.
    assert_eq!(fs::read_to_string(history.index_path()).unwrap(), recorded);
    fs::remove_file(history.index_path()).unwrap();
    history.index();
    let walked = fs::read_to_string(history.index_path()).unwrap();
    assert_eq!(records(&recorded), records(&walked));
}

#[test]
fn a_write_adds_to_the_file_without_reading_it() {
    let history = History::new();
    fs::write(history.index_path(), "not an index\n").unwrap();

    history.write(None, &[create()], &mut recorder(&history));

    let file = fs::read_to_string(history.index_path()).unwrap();
    assert!(file.starts_with("not an index\nC "), "{file}");
}

#[test]
fn a_write_on_top_of_one_that_was_not_recorded_leaves_no_gap() {
    let history = History::new();
    let mut recorder = recorder(&history);
    let create = history.write(None, &[create()], &mut recorder).remove(0);
    let task = create.entity();
    // As after a ref movement that the gc guard failed on.
    let missed = history.change(task, &["missed"]).remove(0);
    let recorded = history
        .write(Some(task), &[body("recorded")], &mut recorder)
        .remove(0);

    let mut index = history.index();

    let tips = [history.tip(); 2];
    for (a, b) in [(&create, &missed), (&missed, &recorded)] {
        assert_eq!(order(&history, &mut index, tips, a, b), [true, false]);
    }
}

#[test]
fn a_movement_that_is_not_a_write_records_nothing() {
    let history = History::new();
    history.create();
    let tip = history.tip();

    recorder(&history).moved(StoreRef::Entity(TASKS), None, tip, Movement::Moved);

    assert!(!history.index_path().exists());
}

#[test]
fn a_file_that_cannot_be_written_is_reported_once_and_the_writes_go_on() {
    let history = History::new();
    fs::create_dir(history.index_path()).unwrap();
    let reports = Rc::new(RefCell::new(Vec::new()));
    let mut recorder = Recorder::new(history.index_path(), {
        let reports = reports.clone();
        move |error: &SaveError| reports.borrow_mut().push(error.to_string())
    });

    let task = history.write(None, &[create()], &mut recorder)[0].entity();
    history.write(Some(task), &[body("a")], &mut recorder);

    assert_eq!(
        *reports.borrow(),
        [format!(
            "Couldn't save Trail's local history index: {}.",
            history.index_path().display()
        )]
    );
}

#[test]
fn what_a_merge_appended_is_introduced_by_the_merge_commit() {
    let history = History::new();
    let task = history.create().entity();
    let base = history.tip();
    history.change(task, &["left"]);
    let left = history.tip();
    history.reset(base);
    history.change(task, &["right"]);
    let right = history.tip();
    let mut index = history.index();
    let appended = merge_made(task, 10, "merged");

    let merge = merge_commit(
        || open(&history.repository),
        TASKS,
        left,
        std::slice::from_ref(&appended),
    );
    let name = StoreRef::Entity(TASKS);
    recorder(&history).moved(name, Some(right), merge, Movement::Moved);
    index.moved(&history.store, TASKS, merge).unwrap();

    let file = fs::read_to_string(history.index_path()).unwrap();
    let introduction = format!("I {} {merge}", appended.id());
    assert!(file.lines().any(|line| line == introduction), "{file}");
}
