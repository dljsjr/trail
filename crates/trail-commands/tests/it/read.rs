use std::cell::RefCell;
use std::os::unix::fs::MetadataExt;
use std::rc::Rc;
use std::{error::Error, fmt::Display};

use trail_commands::{Diagnostics, Session};
use trail_store::Store;
use trail_testkit::GixFixture;

use crate::{CloneConfig, project};

fn board_for_show() -> (GixFixture, Session<CloneConfig>) {
    let repo = GixFixture::new();
    let mut session = Session::init(
        repo.open(),
        CloneConfig::default(),
        Rc::new(()),
        crate::schema(),
    )
    .unwrap();
    session.project_create(project("APP")).unwrap();
    (repo, session)
}

fn create_task(session: &mut Session<CloneConfig>, title: &str) -> trail_views::TaskSummary {
    create_task_in(session, "APP", title)
}

fn create_task_in(
    session: &mut Session<CloneConfig>,
    project: &str,
    title: &str,
) -> trail_views::TaskSummary {
    session
        .task_create(
            &project.parse().unwrap(),
            None,
            trail_task::Draft {
                title: title.parse().unwrap(),
                kind: None,
                priority: None,
                body: Some("The full task body.".parse().unwrap()),
            },
            Default::default(),
        )
        .unwrap()
}

fn reopen(repo: &GixFixture) -> Session<CloneConfig> {
    Session::open(
        Store::open(repo.open()).unwrap(),
        CloneConfig::default(),
        Rc::new(()),
        crate::schema(),
    )
}

#[test]
fn show_reuses_the_cache_root_across_sessions_without_moving_the_ref() {
    let (repo, mut session) = board_for_show();
    let expected = create_task(&mut session, "Cache me");
    let reference = expected.key.parse().unwrap();
    let tip = repo.open().tip().unwrap();
    let root = repo.path().join("trail/cache/root");

    let initial_root = root
        .metadata()
        .expect("creating a task should warm the cache");
    assert_eq!(session.task_show(&reference).unwrap().summary, expected);
    assert_eq!(
        reopen(&repo).task_show(&reference).unwrap().summary,
        expected
    );

    assert_eq!(root.metadata().unwrap().ino(), initial_root.ino());
    assert_eq!(repo.open().tip().unwrap(), tip);
}

#[test]
fn the_first_show_builds_checked_rows_for_other_tasks_too() {
    let (repo, mut session) = board_for_show();
    let expected = create_task(&mut session, "Selected");
    let peer = create_task(&mut session, "Not selected");
    let cache = repo.path().join("trail/cache");
    std::fs::remove_dir_all(&cache).unwrap();
    assert!(!cache.exists());

    let reference = expected.key.parse().unwrap();
    assert_eq!(session.task_show(&reference).unwrap().summary, expected);
    let store = Store::open(repo.open()).unwrap();
    let log = store
        .head()
        .unwrap()
        .log_location(trail_op::EntityType::Task, peer.id)
        .unwrap()
        .unwrap()
        .object_id()
        .to_string();
    let object = repo.path().join("objects").join(&log[..2]).join(&log[2..]);
    std::fs::rename(object, repo.path().join("hidden-object")).unwrap();

    assert_eq!(
        reopen(&repo)
            .task_show(&peer.key.parse().unwrap())
            .unwrap()
            .summary,
        peer
    );
}

#[test]
fn show_rebuilds_if_the_rows_file_rolls_back_to_an_older_extent() {
    let (repo, mut session) = board_for_show();
    let initial = create_task(&mut session, "Old title");
    let reference = initial.key.parse().unwrap();
    session.task_show(&reference).unwrap();
    let rows = repo.path().join("trail/cache/rows");
    let old = std::fs::read(&rows).unwrap();
    let current = session
        .task_update(
            &reference,
            trail_task::Changes {
                title: Some("Current title".parse().unwrap()),
                ..Default::default()
            },
            Default::default(),
        )
        .unwrap();
    session.task_show(&reference).unwrap();
    std::fs::write(&rows, old).unwrap();
    let root = repo.path().join("trail/cache/root");
    let prior = std::fs::File::open(&root).unwrap();

    assert_eq!(
        reopen(&repo).task_show(&reference).unwrap().summary,
        current
    );

    assert_ne!(
        root.metadata().unwrap().ino(),
        prior.metadata().unwrap().ino()
    );
}

#[test]
fn a_write_rebuilds_a_doubtful_task_row_before_publishing() {
    let (repo, mut session) = board_for_show();
    let target = create_task(&mut session, "Before");
    let tip = repo.open().tip().unwrap().unwrap();
    let rows = repo.path().join("trail/cache/rows");
    let mut bytes = std::fs::read(&rows).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    std::fs::write(&rows, bytes).unwrap();

    let updated = session
        .task_update(
            &target.id.to_string().parse().unwrap(),
            trail_task::Changes {
                title: Some("After".parse().unwrap()),
                ..Default::default()
            },
            Default::default(),
        )
        .unwrap();

    assert_eq!(updated.title.as_str(), "After");
    let backend = repo.open();
    let published = backend.commit(backend.tip().unwrap().unwrap()).unwrap();
    assert_eq!(published.parents, [tip]);
}

#[test]
fn show_still_takes_a_cache_hit_with_git_replacements() {
    let (repo, mut session) = board_for_show();
    let shown = create_task(&mut session, "Selected");
    let peer = create_task(&mut session, "Replaced");
    let reference = shown.key.parse().unwrap();
    session.task_show(&reference).unwrap();
    let store = Store::open(repo.open()).unwrap();
    let snapshot = store.snapshot().unwrap();
    let replaced = snapshot
        .log_id(trail_op::EntityType::Task, peer.id)
        .unwrap();
    let other = snapshot
        .log_id(trail_op::EntityType::Task, shown.id)
        .unwrap();
    let replacements = repo.path().join("refs/replace");
    std::fs::create_dir_all(&replacements).unwrap();
    std::fs::write(
        replacements.join(replaced.to_string()),
        format!("{other}\n"),
    )
    .unwrap();
    let root = repo.path().join("trail/cache/root");
    let before = root.metadata().unwrap().ino();

    assert_eq!(reopen(&repo).task_show(&reference).unwrap().summary, shown);

    assert_eq!(root.metadata().unwrap().ino(), before);
}

fn board_with_an_open_rule_conflict() -> (
    GixFixture,
    Session<CloneConfig>,
    trail_keys::TaskRef,
    trail_id::EntityId,
) {
    let (repo, mut session) = board_for_show();
    let target = create_task(&mut session, "Selected");
    session.project_create(project("OPS")).unwrap();
    let peer = create_task_in(&mut session, "OPS", "Open blocker");
    create_task(&mut session, "Unrelated");
    let reference = target.key.parse().unwrap();
    session
        .task_complete(
            &reference,
            session.schema().parse_task_resolution("DONE").unwrap(),
        )
        .unwrap();
    let store = Store::open(repo.open()).unwrap();
    let mut guard = store.lock(|_| {}).unwrap();
    let mut txn = guard.txn().unwrap();
    // This log is the result of integrating a new block into a completed task.
    let payload = trail_payload::encode_relation(trail_payload::Relation {
        relation: session.schema().blocker_relation().clone(),
        peer: peer.id,
    })
    .unwrap();
    txn.append(
        trail_op::EntityType::Task,
        Some(target.id),
        vec![trail_store::NewOperation {
            kind: trail_op::OpKind::AddRelation,
            ts: trail_op::Timestamp::EPOCH,
            payload,
            origin: trail_store::NewOrigin::Command(target.reporter.id),
            resolves: Default::default(),
        }],
    )
    .unwrap();
    txn.commit(&trail_backend_gix::CommitMeta {
        name: "Test User",
        email: "test@example.com",
        seconds: 0,
        message: "Integrate the blocker",
    })
    .unwrap()
    .confirm()
    .unwrap();
    drop(guard);
    (repo, session, reference, peer.id)
}

#[test]
fn warm_show_keeps_the_current_rule_conflict() {
    let (repo, session, reference, peer) = board_with_an_open_rule_conflict();
    let initial = session.task_show(&reference).unwrap();
    assert!(
        matches!(&initial.rule_conflicts[..], [trail_views::RuleConflict::OpenBlocker { blocker, .. }] if blocker.id == peer)
    );
    assert_eq!(reopen(&repo).task_show(&reference).unwrap(), initial);
}

#[test]
fn a_filtered_search_keeps_rule_facts_from_tasks_that_did_not_match() {
    let (_repo, session, _, peer) = board_with_an_open_rule_conflict();
    let expected = session
        .task_show(&peer.to_string().parse().unwrap())
        .unwrap();

    let tasks = session
        .task_list(trail_commands::TaskFilter {
            project: Some(&"OPS".parse().unwrap()),
            search: Some(&trail_commands::Query::regex("has an open blocker").unwrap()),
            ..Default::default()
        })
        .unwrap();

    assert!(
        matches!(&expected.rule_conflicts[..], [trail_views::RuleConflict::OpenBlocker { blocker, .. }] if blocker.id == peer)
    );
    assert_eq!(tasks, [expected.summary]);
}

#[test]
fn an_unwritable_cache_reports_one_warning_and_still_shows_the_task() {
    let (repo, mut session) = board_for_show();
    let expected = create_task(&mut session, "Cache cannot be reached");
    let cache = repo.path().join("trail/cache");
    std::fs::remove_dir_all(&cache).unwrap();
    std::fs::write(&cache, b"A file blocks the cache directory").unwrap();
    let warnings = Rc::new(RecordWarnings::default());
    let session = Session::open(
        Store::open(repo.open()).unwrap(),
        CloneConfig::default(),
        warnings.clone(),
        crate::schema(),
    );

    assert_eq!(
        session
            .task_show(&expected.key.parse().unwrap())
            .unwrap()
            .summary,
        expected
    );

    let warnings = warnings.0.borrow();
    let [warning] = warnings.as_slice() else {
        panic!("expected one cache warning: {warnings:?}");
    };
    assert_eq!(warning, "Trail continued without saving its local cache.");
}

#[test]
fn an_unwritable_cache_warns_once_without_stopping_a_write() {
    let (repo, _) = board_for_show();
    let cache = repo.path().join("trail/cache");
    std::fs::remove_dir_all(&cache).unwrap();
    std::fs::write(&cache, b"Cannot create the cache directory").unwrap();
    let warnings = Rc::new(RecordWarnings::default());
    let mut session = Session::open(
        Store::open(repo.open()).unwrap(),
        CloneConfig::default(),
        warnings.clone(),
        crate::schema(),
    );

    let created = session.project_create(project("NEW")).unwrap();

    let store = Store::open(repo.open()).unwrap();
    assert!(
        store
            .snapshot()
            .unwrap()
            .contains(trail_op::EntityType::Project, created.id)
    );
    let warnings = warnings.0.borrow();
    let [warning] = warnings.as_slice() else {
        panic!("expected one warning, found {warnings:?}");
    };
    assert_eq!(warning, "Trail continued without saving its local cache.");
}

#[derive(Default)]
struct RecordWarnings(RefCell<Vec<String>>);

impl Diagnostics for RecordWarnings {
    fn progress(&self, _: &dyn Display) {}

    fn warn(&self, warning: &(dyn Error + 'static)) {
        self.0.borrow_mut().push(warning.to_string());
    }
}
