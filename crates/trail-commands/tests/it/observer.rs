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
