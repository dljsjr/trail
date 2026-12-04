use std::{cell::RefCell, rc::Rc};

use trail_commands::Session;
use trail_layout::StoreRef;
use trail_object_id::ObjectId;
use trail_op::EntityType;
use trail_store::{Movement, RefObserver};
use trail_testkit::GixFixture;

use crate::{CloneConfig, project};

#[derive(Clone, Default)]
struct Writes(Rc<RefCell<Vec<(StoreRef, usize)>>>);

impl RefObserver for Writes {
    fn moved(&mut self, name: StoreRef, _: Option<ObjectId>, _: ObjectId, movement: Movement<'_>) {
        let Movement::Write { appended } = movement else {
            panic!("a command only writes: {movement:?}");
        };
        self.0.borrow_mut().push((name, appended.len()));
    }
}

#[test]
fn the_observer_hears_of_every_write_of_a_command() {
    let repo = GixFixture::new();
    let writes = Writes::default();
    let mut session = Session::init(
        repo.open(),
        CloneConfig::default(),
        (),
        Default::default(),
        Rc::new(()),
        crate::schema(),
    )
    .unwrap()
    .observing(Box::new(writes.clone()));

    // The first write also creates the author's identity, in its own commit.
    session.project_create(project("APP")).unwrap();

    assert_eq!(
        *writes.0.borrow(),
        [
            (StoreRef::Entity(EntityType::Identity), 1),
            (StoreRef::Entity(EntityType::Project), 1),
        ]
    );
}
