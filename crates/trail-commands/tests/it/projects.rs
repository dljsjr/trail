use trail_backend_mem::Mem;
use trail_commands::{Error, Session};

use crate::{CloneConfig, project};

fn session() -> Session<Mem, CloneConfig, ()> {
    Session::init(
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
    let mut session = session();
    assert!(session.project_list().unwrap().is_empty());
    let app = session.project_create(project("APP")).unwrap();
    let bug = session.project_create(project("BUG")).unwrap();

    let listed = session.project_list().unwrap();
    assert_eq!(listed.len(), 2);
    assert!(listed.contains(&app) && listed.contains(&bug));
    assert_eq!(session.project_show(&"BUG".parse().unwrap()).unwrap(), bug);
}

#[test]
fn refuses_to_show_an_unknown_project() {
    let mut session = session();
    session.project_create(project("APP")).unwrap();

    assert!(matches!(
        session.project_show(&"MISSING".parse().unwrap()),
        Err(Error::ProjectNotFound(key)) if key.as_str() == "MISSING"
    ));
}
