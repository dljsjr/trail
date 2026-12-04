//! Seeds a history of one task commit per write, ending in a long run on one
//! busy task, and times what the operation index costs on it.

use std::{
    env,
    error::Error,
    fs,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

use trail_backend_gix::{CommitMeta, Git};
use trail_config::MinKeyLength;
use trail_conflict_detect::Causality;
use trail_fsync::Durability;
use trail_id::EntityId;
use trail_jcs::Value;
use trail_layout::StoreRef;
use trail_log::Log;
use trail_object_id::ObjectId;
use trail_op::{CanonicalObject, EntityType, OpKind, Record};
use trail_opindex::{OpIndex, Recorder};
use trail_store::{Movement, NewOperation, NewOrigin, RefObserver, Store};

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

const TASKS: EntityType = EntityType::Task;
const AUTHOR: &str = "0000000000000000000000000000000000000000000000000000";
const META: CommitMeta<'static> = CommitMeta {
    name: "Trail Benchmark",
    email: "benchmark@example.com",
    seconds: 1_795_737_600,
    message: "Benchmark write",
};
/// New writes that a fetch brings, for the walk that follows.
const NEW_WRITES: usize = 100;

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [repository, tasks, writes, busy] = args.as_slice() else {
        return Err("usage: trail-bench-opindex NEW_REPOSITORY TASKS WRITES BUSY_WRITES".into());
    };
    measure(
        Path::new(repository),
        tasks.parse()?,
        writes.parse()?,
        busy.parse()?,
    )
}

fn measure(repository: &Path, tasks: usize, writes: usize, busy: usize) -> Result<()> {
    let store = init(repository)?;
    let ids = create_tasks(&store, tasks)?;
    for number in 0..writes {
        write(&store, ids[number % ids.len()], status(number)?, &mut ())?;
    }
    let busy_task = ids[0];
    for number in 0..busy {
        write(&store, busy_task, change(number)?, &mut ())?;
    }
    println!("commits: {}", writes + busy + 1);

    let path = repository.join(".git/trail/opindex");
    let load = || OpIndex::load(path.clone(), |error| eprintln!("{error}"), &store);
    let (built, time) = timed(load);
    drop(built?);
    println!("build from the refs: {}", milliseconds(time));
    let (loaded, time) = timed(load);
    let mut index = loaded?;
    println!("load: {}", milliseconds(time));
    println!("index file: {} bytes", fs::metadata(&path)?.len());

    let before = tip(&store)?;
    for number in 0..NEW_WRITES {
        write(&store, busy_task, change(busy + number)?, &mut ())?;
    }
    let after = tip(&store)?;
    let (moved, time) = timed(|| index.moved(&store, TASKS, after));
    moved?;
    println!(
        "walk of new writes to the busy task: {} for {NEW_WRITES} commits",
        milliseconds(time)
    );

    let mut recorder = Recorder::new(path.clone(), |error| eprintln!("{error}"));
    let appended = busy_records(&store, busy_task)?;
    let last = &appended[appended.len() - 1..];
    let movement = Movement::Write { appended: last };
    let (_, time) =
        timed(|| recorder.moved(StoreRef::Entity(TASKS), Some(before), after, movement));
    println!("recording one write: {}", milliseconds(time));

    let (history, time) = timed(|| index.causality(&store, TASKS, [after, before]));
    let history = history?;
    let held = &appended[..appended.len() - NEW_WRITES];
    let pairs = 1_000;
    let (asked, asking) = timed(|| {
        (0..pairs).try_for_each(|pair| {
            let a = &held[pair * 7 % held.len()];
            let b = &held[pair * 13 % held.len()];
            history.precedes(a, b).map(drop)
        })
    });
    asked?;
    println!(
        "causality: {} to restrict to two tips, {} for {pairs} questions",
        milliseconds(time),
        milliseconds(asking)
    );
    Ok(())
}

fn timed<T>(work: impl FnOnce() -> T) -> (T, Duration) {
    let start = Instant::now();
    let result = work();
    (result, start.elapsed())
}

fn milliseconds(time: Duration) -> String {
    format!("{:.3} ms", time.as_secs_f64() * 1000.0)
}

fn init(repository: &Path) -> Result<Store> {
    let status = Command::new("git")
        .args(["init", "--quiet"])
        .arg(repository)
        .status()?;
    if !status.success() {
        return Err(format!("git init failed with {status}").into());
    }
    let checked = trail_repository::open(repository)?;
    let backend = Git::open(&checked, Durability::Off)?;
    Ok(Store::init(
        backend,
        MinKeyLength::default(),
        &META,
        |_| {},
        &mut (),
    )?)
}

fn tip(store: &Store) -> Result<ObjectId> {
    store
        .tip(StoreRef::Entity(TASKS))?
        .ok_or_else(|| "the history has no task".into())
}

fn operation(kind: OpKind, payload: CanonicalObject) -> Result<NewOperation> {
    Ok(NewOperation {
        kind,
        payload,
        origin: NewOrigin::Command(AUTHOR.parse()?),
        ts: trail_op::Timestamp::try_from(1_795_737_600_000_u64)?,
        resolves: Default::default(),
    })
}

fn create_tasks(store: &Store, tasks: usize) -> Result<Vec<EntityId>> {
    let lock = store.lock(|_| {})?;
    let mut txn = lock.txn(TASKS)?;
    let ids = (0..tasks)
        .map(|number| {
            let create = format!(
                r#"{{"fields":{{"title":"Task {number}"}},"placement":{{"kind":"TASK","parent":null,"project":"{AUTHOR}"}}}}"#
            );
            let create = operation(OpKind::Create, CanonicalObject::from_bytes(create.as_bytes())?)?;
            Ok(txn.append(None, vec![create])?[0].entity())
        })
        .collect::<Result<_>>()?;
    txn.commit(&META, &mut ())?;
    Ok(ids)
}

fn status(number: usize) -> Result<NewOperation> {
    let value = Value::String(format!("status {number}"));
    operation(
        OpKind::SetField,
        trail_payload::encode_set_field("status".parse()?, value)?,
    )
}

/// A change to the busy task: mostly fields, and every fourth one a body of a
/// couple of kilobytes.
fn change(number: usize) -> Result<NewOperation> {
    if !number.is_multiple_of(4) {
        return status(number);
    }
    let body = format!("{number} {}", "busy ".repeat(400));
    operation(OpKind::SetBody, trail_payload::encode_set_body(body)?)
}

fn write(
    store: &Store,
    task: EntityId,
    change: NewOperation,
    observer: &mut dyn RefObserver,
) -> Result<()> {
    let lock = store.lock(|_| {})?;
    let mut txn = lock.txn(TASKS)?;
    txn.append(Some(task), vec![change])?;
    txn.commit(&META, observer)?;
    Ok(())
}

fn busy_records(store: &Store, task: EntityId) -> Result<Vec<Record>> {
    let log = store
        .snapshot(TASKS)?
        .log(task)?
        .ok_or("the busy task has no history")?;
    Ok(Log::at(TASKS, log.entity, log.records)?
        .entries()
        .iter()
        .map(|entry| entry.record().clone())
        .collect())
}
