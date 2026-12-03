use std::{env, error::Error, fs, num::NonZeroUsize, path::Path, process::Command};

use trail_backend::CommitMeta;
use trail_backend_gix::Git;
use trail_fsync::Durability;
use trail_id::EntityId;
use trail_jcs::Value;
use trail_log::Log;
use trail_op::{CanonicalObject, EntityType, OpKind, Source};
use trail_render::Renderer;
use trail_store::{NewOperation, Store};
use trail_task::{Body, Changes, Draft};
use trail_vocab::Vocabulary;

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

const NAME: &str = "Trail Benchmark";
const EMAIL: &str = "benchmark@example.com";
const TIMESTAMP: u64 = 1_795_737_600_000;

struct Row {
    field_changes: usize,
    body_changes: usize,
    body_bytes: usize,
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [repo, count, seed, distribution] = args.as_slice() else {
        return Err(
            "usage: trail-bench-store NEW_REPOSITORY TASK_COUNT SEED E4_DISTRIBUTION_CSV".into(),
        );
    };
    let count: NonZeroUsize = count.to_str().ok_or("expected a task count")?.parse()?;
    let seed = seed.to_str().ok_or("expected an integer seed")?.parse()?;
    let rows = read_distribution(Path::new(distribution))?;
    build(Path::new(repo), count, &rows, seed)
}

fn read_distribution(path: &Path) -> Result<Vec<Row>> {
    let csv = fs::read_to_string(path)?;
    let mut lines = csv.lines();
    if lines.next() != Some("field_changes,body_changes,body_bytes") {
        return Err(format!("{}: expected the E4 distribution header", path.display()).into());
    }
    let rows = lines
        .enumerate()
        .map(|(index, line)| {
            let error = || {
                format!(
                    "{}:{}: expected three nonnegative integers",
                    path.display(),
                    index + 2
                )
            };
            let values: Vec<_> = line
                .split(',')
                .map(str::parse)
                .collect::<std::result::Result<_, _>>()
                .map_err(|_| error())?;
            let &[field_changes, body_changes, body_bytes] = values.as_slice() else {
                return Err(error());
            };
            Ok(Row {
                field_changes,
                body_changes,
                body_bytes,
            })
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if rows.is_empty() {
        return Err(format!("{}: no E4 distribution rows", path.display()).into());
    }
    Ok(rows)
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn sample(&mut self, len: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^= z >> 31;
        ((u128::from(z) * len as u128) >> 64) as usize
    }
}

fn build(path: &Path, count: NonZeroUsize, rows: &[Row], seed: u64) -> Result<()> {
    init_git(path)?;
    let key = "BENCH".parse()?;
    let checked = trail_repo_check::check(trail_discover::discover(path)?)?;
    let (mut session, _) =
        trail_commands_git::init(checked, Default::default(), (), |_| {}, |_| {})?;
    let project = session.project_create(trail_project::Draft::new(
        key,
        "Benchmark board".parse()?,
        None,
        None,
        None,
    ))?;
    let checked = trail_repo_check::check(trail_discover::discover(path)?)?;
    let author = trail_git_config::identity(&checked)?.expect("project creation saved an identity");
    let store = Store::open(Git::open(&checked, Durability::Off)?)?;
    // The seed controls history shapes, not IDs: Store uses random nonces.
    // Batch generation avoids reading the whole store for each edit.
    let mut rng = SplitMix64(seed);
    let mut probe = None;
    {
        let lock = store.lock(|_| {})?;
        let mut txn = lock.txn(EntityType::Task)?;
        let task_type = EntityType::Task.as_str().parse()?;
        for task in 1..=count.get() {
            let row = &rows[rng.sample(rows.len())];
            let (ops, deferred_body) =
                task_history(session.vocabulary(), project.id, author, task, row)?;
            let records = txn.append(None, ops)?;
            let log = Log::new(&task_type, records.iter().cloned())?;
            if let Some(body) = deferred_body {
                probe = Some((log.entity(), body));
            }
        }
        txn.commit(
            &CommitMeta {
                name: NAME,
                email: EMAIL,
                seconds: (TIMESTAMP / 1000) as i64,
                message: "Build benchmark task logs",
            },
            &mut (),
        )?;
    }
    let (id, body) = probe.expect("the first task reserved a body update to render the board");
    let renderer = Renderer::for_working_tree(checked.location());
    let (mut session, _) = trail_commands_git::open(checked, renderer, |_| {}, |_| {})?;
    session.task_update(
        &id.to_string().parse()?,
        Changes {
            body: Some(body),
            ..Changes::default()
        },
    )?;
    git(path, &["config", "--local", "trail.durability", "full"])?;
    println!("{id}");
    Ok(())
}

fn task_history(
    vocabulary: &Vocabulary,
    project: EntityId,
    author: EntityId,
    task: usize,
    row: &Row,
) -> Result<(Vec<NewOperation>, Option<Body>)> {
    let op = |kind, payload: CanonicalObject| NewOperation {
        entity_type: EntityType::Task,
        kind,
        payload,
        author: Some(author),
        source: Source::Command,
        ts: TIMESTAMP,
        resolves: vec![],
        meta: None,
    };
    let draft = Draft {
        title: format!("Benchmark task {task}").parse()?,
        kind: None,
        priority: None,
        body: None,
    };
    let mut ops = vec![op(
        OpKind::Create,
        trail_payload::encode_create(draft.create(vocabulary, project, None, author)?)?,
    )];
    let body = |revision| -> Result<NewOperation> {
        let text = body_text(task, revision, row.body_bytes);
        Ok(op(OpKind::SetBody, trail_payload::encode_set_body(text)?))
    };
    let mut body_revisions = 0..=row.body_changes;
    // Complete one real Session write to populate all the rendered pages,
    // without adding an operation beyond the sampled history.
    let deferred = if task == 1 {
        let revision = body_revisions
            .next_back()
            .expect("the initial body is present");
        Some(body_text(task, revision, row.body_bytes).parse()?)
    } else {
        None
    };
    if let Some(initial) = body_revisions.next() {
        ops.push(body(initial)?);
    }
    let title: trail_payload::FieldName = "title".parse()?;
    for revision in 1..=row.field_changes {
        let value = Value::String(format!("Benchmark task {task}: revision {revision}"));
        ops.push(op(
            OpKind::SetField,
            trail_payload::encode_set_field(title.clone(), value)?,
        ));
    }
    for revision in body_revisions {
        ops.push(body(revision)?);
    }
    Ok((ops, deferred))
}

fn body_text(task: usize, revision: usize, bytes: usize) -> String {
    const WORDS: &[&str] = &[
        "the", "import", "progress", "should", "show", "while", "large", "files", "load", "agent",
        "review", "status", "branch", "merge", "fails", "when", "cache", "is", "stale", "write",
        "tests", "for", "every", "edge", "build", "board", "read", "run", "data", "commit", "note",
        "measure",
    ];
    let mut rng = SplitMix64(task as u64 ^ (revision as u64).rotate_left(32));
    let mut text = String::with_capacity(bytes);
    for word in 1.. {
        if text.len() >= bytes {
            break;
        }
        text.push_str(WORDS[rng.sample(WORDS.len())]);
        text.push(if word % 12 == 0 { '\n' } else { ' ' });
    }
    text.truncate(bytes);
    text
}

fn init_git(path: &Path) -> Result<()> {
    fs::create_dir(path)?;
    git(path, &["init", "--quiet", "--template="])?;
    git(path, &["config", "--local", "user.name", NAME])?;
    git(path, &["config", "--local", "user.email", EMAIL])?;
    git(path, &["config", "--local", "trail.durability", "off"])
}

fn git(path: &Path, args: &[&str]) -> Result<()> {
    let mut command = Command::new("git");
    for (key, _) in env::vars_os() {
        if key.to_str().is_some_and(|key| key.starts_with("GIT_")) {
            command.env_remove(key);
        }
    }
    let status = command
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .current_dir(path)
        .args(args)
        .status()?;
    if !status.success() {
        return Err(format!("git {args:?} in {} failed: {status}", path.display()).into());
    }
    Ok(())
}
