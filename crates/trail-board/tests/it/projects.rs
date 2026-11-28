use trail_backend_mem::Mem;
use trail_board::{Board, Error};

use crate::{CloneConfig, project};

fn board() -> Board<Mem, CloneConfig, ()> {
    Board::init(
        Mem::default(),
        CloneConfig::default(),
        (),
        Default::default(),
        |_| {},
    )
    .unwrap()
}

#[test]
fn lists_every_project_and_shows_one_by_key() {
    let mut board = board();
    assert!(board.project_list().unwrap().is_empty());
    let app = board.project_create(project("APP")).unwrap();
    let bug = board.project_create(project("BUG")).unwrap();

    let listed = board.project_list().unwrap();
    assert_eq!(listed.len(), 2);
    assert!(listed.contains(&app) && listed.contains(&bug));
    assert_eq!(board.project_show(&"BUG".parse().unwrap()).unwrap(), bug);
}

#[test]
fn refuses_to_show_an_unknown_project() {
    let mut board = board();
    board.project_create(project("APP")).unwrap();

    assert!(matches!(
        board.project_show(&"MISSING".parse().unwrap()),
        Err(Error::ProjectNotFound(key)) if key.as_str() == "MISSING"
    ));
}
