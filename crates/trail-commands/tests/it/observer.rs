use std::{cell::RefCell, rc::Rc};

use trail_commands::Session;
use trail_object_id::ObjectId;
use trail_op::EntityType;
use trail_store::{Movement, RefObserver};
use trail_testkit::GixFixture;

use crate::{CloneConfig, project};

#[derive(Clone, Default)]
struct Writes(Rc<RefCell<Vec<Vec<EntityType>>>>);

impl RefObserver for Writes {
    fn moved(&mut self, _: Option<ObjectId>, _: ObjectId, movement: Movement<'_>) {
        let Movement::KnownIntroductions { appended } = movement else {
            panic!("a command only writes: {movement:?}");
        };
        self.0
            .borrow_mut()
            .push(appended.iter().map(|record| record.entity_type()).collect());
    }
}

#[test]
fn the_observer_hears_of_every_write_of_a_command() {
    let repo = GixFixture::new();
    let writes = Writes::default();
    let mut session = Session::init(
        repo.open(),
        CloneConfig::default(),
        Rc::new(()),
        crate::schema(),
        Box::new(()),
    )
    .unwrap()
    .observing(Box::new(writes.clone()));

    // The first write records its new author along with the project.
    session.project_create(project("APP")).unwrap();

    let mut writes = writes.0.borrow_mut();
    assert_eq!(writes.len(), 1);
    writes[0].sort();
    assert_eq!(writes[0], [EntityType::Project, EntityType::Identity]);
}

struct Rewind {
    data_ref: std::path::PathBuf,
    confirmed: Rc<std::cell::Cell<Option<ObjectId>>>,
}

impl RefObserver for Rewind {
    fn moved(&mut self, before: Option<ObjectId>, after: ObjectId, _: Movement<'_>) {
        self.confirmed.set(Some(after));
        move_ref(&self.data_ref, before.unwrap());
    }
}

fn move_ref(path: &std::path::Path, tip: ObjectId) {
    let replacement = path.with_extension("next");
    std::fs::write(&replacement, format!("{tip}\n")).unwrap();
    std::fs::rename(replacement, path).unwrap();
}

#[test]
fn a_write_acknowledges_the_confirmed_task_even_if_the_live_ref_moves() {
    let repo = GixFixture::new();
    let mut owner = Session::init(
        repo.open(),
        CloneConfig::default(),
        Rc::new(()),
        crate::schema(),
        Box::new(()),
    )
    .unwrap();
    owner.project_create(project("APP")).unwrap();
    let base = repo.open().tip().unwrap();
    let data_ref = repo.path().join("refs/trail/data");
    let confirmed = Rc::new(std::cell::Cell::new(None));
    let mut writer = Session::open(
        trail_store::Store::open(repo.open()).unwrap(),
        CloneConfig::default(),
        Rc::new(()),
        crate::schema(),
    )
    .observing(Box::new(Rewind {
        data_ref: data_ref.clone(),
        confirmed: Rc::clone(&confirmed),
    }));

    let created = writer
        .task_create(
            &"APP".parse().unwrap(),
            None,
            trail_task::Draft {
                title: "New task".parse().unwrap(),
                kind: None,
                priority: None,
                body: None,
            },
            Default::default(),
        )
        .unwrap();

    assert_eq!(repo.open().tip().unwrap(), base);
    move_ref(&data_ref, confirmed.get().unwrap());
    assert_eq!(
        writer
            .task_show(&created.key.parse().unwrap())
            .unwrap()
            .summary,
        created
    );
}

struct RemoveAfterConfirm(std::path::PathBuf);

impl RefObserver for RemoveAfterConfirm {
    fn moved(&mut self, _: Option<ObjectId>, _: ObjectId, _: Movement<'_>) {
        std::fs::remove_file(&self.0).unwrap();
    }
}

#[test]
fn acknowledging_a_task_does_not_reread_unrelated_logs() {
    let repo = GixFixture::new();
    let mut session = Session::init(
        repo.open(),
        CloneConfig::default(),
        Rc::new(()),
        crate::schema(),
        Box::new(()),
    )
    .unwrap();
    session.project_create(project("APP")).unwrap();
    let app = "APP".parse().unwrap();
    let draft = |title: &str| trail_task::Draft {
        title: title.parse().unwrap(),
        kind: None,
        priority: None,
        body: None,
    };
    let unrelated = session
        .task_create(&app, None, draft("Other task"), Default::default())
        .unwrap();
    let store = trail_store::Store::open(repo.open()).unwrap();
    let log = store
        .snapshot()
        .unwrap()
        .log_id(EntityType::Task, unrelated.id)
        .unwrap()
        .to_string();
    let (prefix, rest) = log.split_at(2);
    let object = repo.path().join("objects").join(prefix).join(rest);
    let mut session = session.observing(Box::new(RemoveAfterConfirm(object.clone())));

    let created = session
        .task_create(&app, None, draft("New task"), Default::default())
        .unwrap();

    assert!(
        !object.exists(),
        "the write must confirm before reporting success"
    );
    assert_eq!(created.title.as_str(), "New task");
}
