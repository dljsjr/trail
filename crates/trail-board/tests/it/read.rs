use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use trail_backend::Backend;
use trail_backend_mem::Mem;
use trail_board::{Board, BoardRenderer, BoardView, RenderError, TaskFilter};
use trail_store::Store;

use crate::CloneConfig;

/// Reports a hand edit for as long as a write is in progress, as a reader that
/// compares files with a record that the writer is about to replace does.
struct DuringWrite {
    writing: Arc<AtomicBool>,
    first_check_done: mpsc::Sender<()>,
}

impl BoardRenderer for DuringWrite {
    fn before_read(&mut self) -> Result<(), RenderError> {
        let result = if self.writing.load(Ordering::SeqCst) {
            Err("a file does not match the record".into())
        } else {
            Ok(())
        };
        let _ = self.first_check_done.send(());
        result
    }

    fn before_write(&mut self) -> Result<(), RenderError> {
        Ok(())
    }

    fn after_write(&mut self, _: &BoardView) -> Result<(), RenderError> {
        Ok(())
    }
}

#[test]
fn a_read_that_sees_a_mismatch_waits_for_the_write_and_checks_again() {
    let repo = Mem::default();
    Board::init(
        repo.clone(),
        CloneConfig::default(),
        (),
        Default::default(),
        |_| {},
    )
    .unwrap();
    let writing = Arc::new(AtomicBool::new(true));
    let (first_check_done, first_check) = mpsc::channel();
    let write = repo.lock(|_| {}).unwrap();

    let reader = std::thread::spawn({
        let repo = repo.clone();
        let writing = writing.clone();
        move || {
            let renderer = DuringWrite {
                writing,
                first_check_done,
            };
            let mut board = Board::open(
                Store::open(repo).unwrap(),
                CloneConfig::default(),
                renderer,
                |_| {},
            );
            board
                .task_list(TaskFilter {
                    project: None,
                    status: None,
                    parent: None,
                })
                .map(|tasks| tasks.len())
        }
    });
    first_check.recv().unwrap();
    writing.store(false, Ordering::SeqCst);
    drop(write);

    assert_eq!(reader.join().unwrap().unwrap(), 0);
}
