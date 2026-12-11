use std::{cell::Cell, rc::Rc};

use trail_commands::{IdentityConfig, Session};
use trail_id::EntityId;
use trail_identity::Identity;
use trail_object_id::ObjectId;
use trail_op::EntityType;
use trail_store::Store;
use trail_task::Draft;
use trail_testkit::{Fixture, GixFixture};

use crate::{BoxError, CloneConfig, project};

struct DuringSave<F>(F);

impl<F: Fn()> IdentityConfig for DuringSave<F> {
    fn identity(&self) -> Result<Option<EntityId>, BoxError> {
        Ok(None)
    }

    fn user(&self) -> Result<Identity, BoxError> {
        CloneConfig::default().user()
    }

    fn set_identity(&self, _: EntityId) -> Result<(), BoxError> {
        (self.0)();
        Ok(())
    }
}

fn draft(title: &str) -> Draft {
    Draft {
        title: title.parse().unwrap(),
        kind: None,
        priority: None,
        body: None,
    }
}

#[test]
fn a_write_acknowledges_its_task_even_if_the_live_ref_has_advanced() {
    let fixture = Fixture::new();
    let repo = GixFixture::new();
    let mut owner = Session::init(
        repo.open(),
        CloneConfig::default(),
        Rc::new(()),
        crate::schema(),
    )
    .unwrap();
    owner.project_create(project("APP")).unwrap();
    let base = repo
        .open()
        .commit(repo.open().tip().unwrap().unwrap())
        .unwrap()
        .tree;
    let written = Cell::new(None::<ObjectId>);
    let mut writer = Session::open(
        Store::open(repo.open()).unwrap(),
        DuringSave(|| {
            let tip = repo.open().tip().unwrap().unwrap();
            written.set(Some(tip));
            // An external Git writer advances the ref while Trail saves its
            // new author. The commit is reachable, but no longer the live tip.
            let result = fixture.git(
                repo.path(),
                &[
                    "commit-tree",
                    "-m",
                    "External edit",
                    "-p",
                    &tip.to_string(),
                    &base.to_string(),
                ],
            );
            let descendant = String::from_utf8(result.stdout).unwrap();
            fixture.git(
                repo.path(),
                &["update-ref", "refs/trail/data", descendant.trim()],
            );
        }),
        Rc::new(()),
        crate::schema(),
    );

    let created = writer
        .task_create(
            &"APP".parse().unwrap(),
            None,
            draft("New task"),
            Default::default(),
        )
        .unwrap();

    let tip = written.get().unwrap();
    assert_ne!(repo.open().tip().unwrap(), Some(tip));
    fixture.git(
        repo.path(),
        &["update-ref", "refs/trail/data", &tip.to_string()],
    );
    assert_eq!(
        writer
            .task_show(&created.key.parse().unwrap())
            .unwrap()
            .summary,
        created
    );
}

#[test]
fn acknowledging_a_task_does_not_reread_unrelated_logs() {
    let repo = GixFixture::new();
    let mut owner = Session::init(
        repo.open(),
        CloneConfig::default(),
        Rc::new(()),
        crate::schema(),
    )
    .unwrap();
    owner.project_create(project("APP")).unwrap();
    let app = "APP".parse().unwrap();
    let unrelated = owner
        .task_create(&app, None, draft("Other task"), Default::default())
        .unwrap();
    let store = Store::open(repo.open()).unwrap();
    let tree = store
        .snapshot()
        .unwrap()
        .log_id(EntityType::Task, unrelated.id)
        .unwrap()
        .to_string();
    let (prefix, rest) = tree.split_at(2);
    let object = repo.path().join("objects").join(prefix).join(rest);
    let mut writer = Session::open(
        store,
        DuringSave(|| std::fs::remove_file(&object).unwrap()),
        Rc::new(()),
        crate::schema(),
    );

    let created = writer
        .task_create(&app, None, draft("New task"), Default::default())
        .unwrap();

    assert!(
        !object.exists(),
        "the write must save its author before reporting success"
    );
    assert_eq!(created.title.as_str(), "New task");
}
