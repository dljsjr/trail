use std::{cell::RefCell, rc::Rc};

use trail_backend_mem::Mem;
use trail_commands::Session;
use trail_layout::StoreRef;
use trail_op::EntityType;
use trail_store::{Movement, RefObserver};

use crate::{CloneConfig, project};

#[derive(Clone, Default)]
struct Writes(Rc<RefCell<Vec<(StoreRef, usize)>>>);

impl RefObserver<u64> for Writes {
    fn moved(&mut self, name: StoreRef, _: Option<u64>, _: u64, movement: Movement<'_>) {
        let Movement::Write { appended } = movement else {
            panic!("a command only writes: {movement:?}");
        };
        self.0.borrow_mut().push((name, appended.len()));
    }
}

#[test]
fn the_observer_hears_of_every_write_of_a_command() {
    let writes = Writes::default();
    let mut session = Session::init(
        Mem::default(),
        CloneConfig::default(),
        (),
        Default::default(),
        |_| {},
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
