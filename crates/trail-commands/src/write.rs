use std::cell::Cell;

use trail_cache::{Cache, Projected, RowData};
use trail_entity::{Entity, Identity, Task, TaskConflict};
use trail_id::EntityId;
use trail_identity_labels::IdentityNames;
use trail_op::{EntityType, OpKind, OrderedRecords, Timestamp};
use trail_payload::{Assignment, Create};
use trail_schema::{History, LogError, Schema, TaskData, UNASSIGNED};
use trail_store::{
    Appended, Locked, NewOperation, NewOrigin, PreparedTxn, Published, Receipt, Staging, Txn,
};
use trail_views::{PinnedBoard, ProjectState, State, TaskSummary};

use crate::{BoxError, Diagnostics, Error, IdentityConfig, Session, commit_meta, now, rules};

pub(crate) type AuthorId<'a> = dyn FnMut() -> Result<EntityId, Error> + 'a;

pub(crate) enum TaskPlan {
    Write(TaskCommand),
    Unchanged(Box<Task>),
}

pub(crate) struct TaskCommand {
    pub change: Change,
    pub message: &'static str,
}

pub(crate) enum Change {
    Create(Create, Vec<Assignment>),
    Edit(EntityId, Vec<TaskConflict>, Vec<Assignment>),
}

impl Change {
    pub(crate) fn stage_task(
        self,
        staging: &mut Staging<'_>,
        schema: &Schema,
        previous: Option<&History<TaskData>>,
        origin: NewOrigin,
        ts: Timestamp,
    ) -> Result<History<TaskData>, Error> {
        let (entity, records) = ordered(self.append_task(staging, origin, ts)?)?;
        let added = records.iter().len();
        let checked = match previous {
            Some(history) => schema.append_log(history, records),
            None => schema.read_task_log(entity, records),
        };
        check_staged(staging, entity, added, checked)
    }

    pub(crate) fn append_task<'a>(
        self,
        staging: &'a mut Staging<'_>,
        origin: NewOrigin,
        ts: Timestamp,
    ) -> Result<Appended<'a>, Error> {
        let (mut ops, entity, conflicts, assignments) = match self {
            Self::Create(create, initial) => (
                vec![create_operation(create, origin.clone(), ts)?],
                None,
                Vec::new(),
                initial,
            ),
            Self::Edit(entity, conflicts, assignments) => {
                (Vec::new(), Some(entity), conflicts, assignments)
            }
        };
        for assignment in assignments {
            let part = assignment.part();
            let resolves = conflicts
                .iter()
                .filter(|open| open.targets(&part))
                .map(|open| open.id)
                .collect();
            let (kind, payload) = trail_payload::encode_assignment(assignment)?;
            ops.push(NewOperation {
                kind: kind.into(),
                payload,
                origin: origin.clone(),
                ts,
                resolves,
            });
        }
        Ok(staging.append(EntityType::Task, entity, ops)?)
    }
}

pub(crate) fn stage_create<E: Entity>(
    staging: &mut Staging<'_>,
    schema: &Schema,
    create: Create,
    origin: NewOrigin,
    ts: Timestamp,
) -> Result<History<E::Fields>, Error> {
    let staged = staging.append(E::KIND, None, vec![create_operation(create, origin, ts)?])?;
    let (entity, records) = ordered(staged)?;
    check_staged(staging, entity, 1, E::read_log(schema, entity, records))
}

pub(crate) fn append_create(
    staging: &mut Staging<'_>,
    kind: EntityType,
    create: Create,
    origin: NewOrigin,
    ts: Timestamp,
) -> Result<EntityId, Error> {
    Ok(staging
        .append(kind, None, vec![create_operation(create, origin, ts)?])?
        .entity())
}

fn create_operation(
    create: Create,
    origin: NewOrigin,
    ts: Timestamp,
) -> Result<NewOperation, Error> {
    Ok(NewOperation {
        kind: OpKind::Create,
        payload: trail_payload::encode_create(create)?,
        origin,
        ts,
        resolves: Default::default(),
    })
}

fn ordered(staged: Appended<'_>) -> Result<(EntityId, OrderedRecords), Error> {
    let entity = staged.entity();
    let records =
        OrderedRecords::new(staged.records().cloned()).map_err(|source| Error::StagedLog {
            entity,
            source: source.into(),
        })?;
    Ok((entity, records))
}

fn check_staged<F>(
    staging: &Staging<'_>,
    entity: EntityId,
    added: usize,
    checked: Result<History<F>, LogError>,
) -> Result<History<F>, Error> {
    let staged = |source| Error::StagedLog { entity, source };
    let log = checked.map_err(staged)?;
    let snapshot = staging.snapshot()?;
    log.check_written_references(added, |kind, id| {
        staging.contains_staged(kind, id) || snapshot.contains(kind, id)
    })
    .map_err(staged)?;
    Ok(log)
}

pub(crate) struct Author {
    pub id: EntityId,
    name: String,
    email: String,
    created: bool,
}

#[derive(Debug, thiserror::Error)]
#[error(
    "Couldn't save the Git setting `trail.identity`, so the next change can create another identity."
)]
struct IdentitySaveWarning(#[source] BoxError);

impl Author {
    pub(crate) fn load(
        config: &impl IdentityConfig,
        _schema: &Schema,
        state: &ProjectState,
        staging: &mut Staging<'_>,
        ts: Timestamp,
    ) -> Result<Self, Error> {
        Self::load_with(
            config,
            |id| Ok(state.identity(id).map(|read| read.entity.clone())),
            staging,
            ts,
        )
    }

    pub(crate) fn load_with(
        config: &impl IdentityConfig,
        identity: impl FnOnce(EntityId) -> Result<Option<Identity>, Error>,
        staging: &mut Staging<'_>,
        ts: Timestamp,
    ) -> Result<Self, Error> {
        if let Some(id) = config.identity().map_err(Error::IdentityConfig)? {
            if id == UNASSIGNED {
                return Err(Error::ReservedAuthor);
            }
            let identity = identity(id)?.ok_or(Error::MissingIdentity(id))?;
            return Ok(Self {
                id,
                name: identity.name.as_str().to_owned(),
                email: identity
                    .email
                    .as_ref()
                    .map_or_else(String::new, |email| email.as_str().to_owned()),
                created: false,
            });
        }
        let user = config.user().map_err(Error::IdentityConfig)?;
        let id = append_create(
            staging,
            EntityType::Identity,
            user.create(),
            NewOrigin::CreateIdentity,
            ts,
        )?;
        Ok(Self {
            id,
            name: user.name().into(),
            email: user.email().into(),
            created: true,
        })
    }

    fn new_name(&self) -> Option<(EntityId, IdentityNames<'_>)> {
        self.created.then(|| {
            (
                self.id,
                IdentityNames {
                    name: &self.name,
                    aliases: Vec::new(),
                },
            )
        })
    }

    pub(crate) fn commit(
        &self,
        txn: Txn<'_, '_>,
        config: &impl IdentityConfig,
        ts: Timestamp,
        message: &str,
        diagnostics: &dyn Diagnostics,
    ) -> Result<Receipt, Error> {
        let published = txn.commit(&self.meta(ts, message))?;
        self.confirm(published, config, diagnostics)
    }

    fn meta<'a>(&'a self, ts: Timestamp, message: &'a str) -> trail_backend_gix::CommitMeta<'a> {
        commit_meta(&self.name, &self.email, ts, message)
    }

    fn confirm(
        &self,
        published: Published<'_, '_>,
        config: &impl IdentityConfig,
        diagnostics: &dyn Diagnostics,
    ) -> Result<Receipt, Error> {
        let saved = if self.created {
            config.set_identity(self.id)
        } else {
            Ok(())
        };
        match published.confirm() {
            Ok(receipt) => saved.map(|()| receipt).map_err(Error::SaveIdentity),
            Err(error) => {
                if let Err(identity) = saved {
                    diagnostics.warn(&IdentitySaveWarning(identity));
                }
                Err(error.into())
            }
        }
    }
}

pub(crate) fn prepare<'a, 'store>(
    txn: Txn<'a, 'store>,
    board: &PinnedBoard<'_, '_>,
    schema: &Schema,
) -> Result<(PreparedTxn<'a, 'store>, Vec<Projected>), Error> {
    let prepared = txn.prepare()?;
    let hints = prepared
        .staged_logs()?
        .map(|staged| {
            Projected::read_staged(schema, staged?, |kind, id| {
                board.contains(kind, id) || prepared.contains_staged(kind, id)
            })
            .map_err(
                |trail_entity::Error::Log { entity, source }| Error::StagedLog { entity, source },
            )
        })
        .collect::<Result<Vec<_>, Error>>()?;
    Ok((prepared, hints))
}

pub(crate) fn prepare_task<'a, 'store>(
    mut txn: Txn<'a, 'store>,
    board: &PinnedBoard<'_, '_>,
    schema: &Schema,
    change: Change,
    origin: NewOrigin,
    ts: Timestamp,
) -> Result<(PreparedTxn<'a, 'store>, Vec<Projected>, Task), Error> {
    let id = change.append_task(txn.staging(), origin, ts)?.entity();
    let (prepared, hints) = prepare(txn, board, schema)?;
    let task = hints
        .iter()
        .find_map(|projection| {
            let row = projection.row();
            let RowData::Task(task) = &row.data else {
                return None;
            };
            (row.id == id).then_some(())?;
            Some(
                task.as_ref()
                    .clone()
                    .into_task(id, projection.body()?.to_owned()),
            )
        })
        .ok_or(Error::Unlisted(id))?;
    if let Some(refusal) = rules::introduced_cached(schema, board, &task)? {
        return Err(refusal.into());
    }
    Ok((prepared, hints, task))
}

pub(crate) struct BoardWrite<'a, 'store, R> {
    pub result: R,
    pub write: Option<PlannedWrite<'a, 'store>>,
}

pub(crate) struct PlannedWrite<'a, 'store> {
    pub prepared: PreparedTxn<'a, 'store>,
    pub hints: Vec<Projected>,
    pub author: Author,
    pub ts: Timestamp,
    pub message: &'static str,
}

pub(crate) struct Writer<'a, C> {
    pub schema: &'a Schema,
    pub config: &'a C,
    diagnostics: &'a dyn Diagnostics,
}

impl<C: IdentityConfig> Writer<'_, C> {
    pub(crate) fn with_board<R>(
        &self,
        lock: &mut Locked<'_>,
        mut plan: impl for<'txn, 'store> FnMut(
            &PinnedBoard<'_, '_>,
            &'txn mut Locked<'store>,
        ) -> Result<BoardWrite<'txn, 'store, R>, Error>,
    ) -> Result<R, Error> {
        let warned = Cell::new(false);
        let warn = |warning: &trail_cache::Warning| {
            if !warned.replace(true) {
                self.diagnostics.warn(warning);
            }
        };
        let board = PinnedBoard::locked(lock, self.schema, warn)?;
        let BoardWrite { result, write } = match plan(&board, lock) {
            Err(Error::Views(trail_views::Error::CacheDoubt(_))) => {
                let rebuilt = PinnedBoard::rebuild_locked(lock, self.schema, warn)?;
                plan(&rebuilt, lock)?
            }
            result => result?,
        };
        let Some(PlannedWrite {
            prepared,
            hints,
            author,
            ts,
            message,
        }) = write
        else {
            return Ok(result);
        };
        let published = prepared.publish(&author.meta(ts, message))?;
        author.confirm(published, self.config, self.diagnostics)?;
        // A checked cache is optional after the Git publication succeeds.
        if let Err(error) = Cache::refresh(lock, self.schema, hints, warn)
            && !warned.replace(true)
        {
            self.diagnostics.warn(&error);
        }
        Ok(result)
    }

    pub(crate) fn commit_task(
        self,
        mut txn: Txn<'_, '_>,
        state: &State,
        command: TaskCommand,
        author: &Author,
        origin: NewOrigin,
        ts: Timestamp,
    ) -> Result<Task, Error> {
        let previous = match &command.change {
            Change::Edit(id, _, _) => Some(&state.task(*id).ok_or(Error::Unlisted(*id))?.log),
            Change::Create(..) => None,
        };
        let history =
            command
                .change
                .stage_task(txn.staging(), self.schema, previous, origin, ts)?;
        let task = Task::from_log(history.typed());
        if let Some(refusal) = rules::introduced(self.schema, state, &task)? {
            return Err(refusal.into());
        }
        self.commit(txn, author, ts, command.message, task)
    }

    pub(crate) fn commit<T>(
        self,
        txn: Txn<'_, '_>,
        author: &Author,
        ts: Timestamp,
        message: &str,
        result: T,
    ) -> Result<T, Error> {
        author.commit(txn, self.config, ts, message, self.diagnostics)?;
        Ok(result)
    }
}

impl<C: IdentityConfig> Session<C> {
    pub(crate) fn with_write<R>(
        &mut self,
        run: impl FnOnce(Writer<'_, C>, Txn<'_, '_>, &State) -> Result<R, Error>,
    ) -> Result<R, Error> {
        self.with_writer(|writer, mut lock| {
            let mut txn = lock.txn()?;
            let state = State::read_snapshot(txn.staging().snapshot()?, writer.schema)?;
            run(writer, txn, &state)
        })
    }

    pub(crate) fn with_writer<R>(
        &mut self,
        run: impl FnOnce(Writer<'_, C>, Locked<'_>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let diagnostics = self.diagnostics.as_ref();
        let lock = self.store.lock(|message| diagnostics.progress(message))?;
        run(
            Writer {
                schema: &self.schema,
                config: &self.clone_config,
                diagnostics,
            },
            lock,
        )
    }

    pub(crate) fn write_task(
        &mut self,
        mut plan: impl FnMut(
            &PinnedBoard<'_, '_>,
            &Schema,
            &mut AuthorId<'_>,
        ) -> Result<TaskPlan, Error>,
    ) -> Result<TaskSummary, Error> {
        self.with_writer(|writer, mut lock| {
            writer.with_board(&mut lock, |board, lock| {
                let ts = now()?;
                let mut txn = lock.txn_at(board.tip())?;
                let load_author = |staging: &mut Staging<'_>, cached: Option<Author>| {
                    cached.map_or_else(
                        || {
                            Author::load_with(
                                writer.config,
                                |id| Ok(board.identity(id)?),
                                staging,
                                ts,
                            )
                        },
                        Ok,
                    )
                };
                let mut cached = None;
                let command = match plan(board, writer.schema, &mut || {
                    let author = load_author(txn.staging(), cached.take())?;
                    let id = author.id;
                    cached = Some(author);
                    Ok(id)
                })? {
                    TaskPlan::Write(command) => command,
                    TaskPlan::Unchanged(task) => {
                        return Ok(BoardWrite {
                            result: board.proposed_task_summary(&task, None)?,
                            write: None,
                        });
                    }
                };
                let author = load_author(txn.staging(), cached)?;
                let origin = NewOrigin::Command(author.id);
                let (prepared, hints, task) =
                    prepare_task(txn, board, writer.schema, command.change, origin, ts)?;
                let summary = board.proposed_task_summary(&task, author.new_name())?;
                Ok(BoardWrite {
                    result: summary,
                    write: Some(PlannedWrite {
                        prepared,
                        hints,
                        author,
                        ts,
                        message: command.message,
                    }),
                })
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use trail_id::OpId;
    use trail_jcs::Value;
    use trail_schema::fields;
    use trail_store::Store;
    use trail_testkit::GixFixture;

    use super::*;

    fn checked_project(
        store: &Store,
        create: Create,
        author: EntityId,
        ts: Timestamp,
    ) -> Result<(), Error> {
        let schema = Schema::format_1();
        let mut lock = store.lock(|_| {}).unwrap();
        let board = PinnedBoard::locked(&lock, &schema, |_| {}).unwrap();
        let mut txn = lock.txn_at(board.tip()).unwrap();
        append_create(
            txn.staging(),
            EntityType::Project,
            create,
            NewOrigin::Command(author),
            ts,
        )?;
        prepare(txn, &board, &schema)?;
        Ok(())
    }

    #[test]
    fn a_doubtful_plan_is_retried_but_only_one_transaction_publishes() {
        struct Config;
        impl IdentityConfig for Config {
            fn identity(&self) -> Result<Option<EntityId>, BoxError> {
                Ok(None)
            }
            fn user(&self) -> Result<trail_identity::Identity, BoxError> {
                Ok(trail_identity::Identity::from_git_user(
                    Some("Trail".into()),
                    Some("trail@example.com".into()),
                )
                .unwrap())
            }
            fn set_identity(&self, _: EntityId) -> Result<(), BoxError> {
                Ok(())
            }
        }
        let repo = GixFixture::new();
        let ts = Timestamp::EPOCH;
        let store = Store::init(
            repo.open(),
            &commit_meta("Trail", "trail@example.com", ts, "Init"),
            |_| {},
        )
        .unwrap();
        let before = store.tip().unwrap();
        let schema = Schema::format_1();
        let mut attempts = 0;
        let mut lock = store.lock(|_| {}).unwrap();
        let writer = Writer {
            schema: &schema,
            config: &Config,
            diagnostics: &(),
        };

        let id = writer
            .with_board(&mut lock, |board, lock| {
                let mut txn = lock.txn_at(board.tip())?;
                let author =
                    Author::load_with(&Config, |id| Ok(board.identity(id)?), txn.staging(), ts)?;
                let id = author.id;
                let (prepared, hints) = prepare(txn, board, &schema)?;
                attempts += 1;
                assert_eq!(store.tip().unwrap(), before);
                if attempts == 1 {
                    return Err(trail_views::Error::from(trail_cache::Doubt).into());
                }
                Ok(BoardWrite {
                    result: id,
                    write: Some(PlannedWrite {
                        prepared,
                        hints,
                        author,
                        ts,
                        message: "Test write",
                    }),
                })
            })
            .unwrap();

        assert_eq!(attempts, 2);
        let after = store.tip().unwrap();
        assert_eq!(repo.open().commit(after).unwrap().parents, vec![before]);
        let logs = store
            .snapshot()
            .unwrap()
            .logs(EntityType::Identity)
            .unwrap();
        assert_eq!(logs.len(), 1);
        assert_eq!(logs.first().unwrap().entity(), id);
    }

    #[test]
    fn a_staged_write_refuses_a_reference_to_an_identity_outside_the_transaction() {
        let repo = GixFixture::new();
        let ts = Timestamp::EPOCH;
        let store = Store::init(
            repo.open(),
            &commit_meta("Trail", "trail@example.com", ts, "Set up Trail"),
            |_| {},
        )
        .unwrap();
        let create =
            trail_project::Draft::new("APP".parse().unwrap(), "App".parse().unwrap(), None, None)
                .create();
        let author = OpId::of(b"missing author").into();

        let result = checked_project(&store, create, author, ts);

        assert!(
            matches!(result, Err(Error::StagedLog { source: trail_schema::LogError::MissingReference { kind: EntityType::Identity, target, .. }, .. }) if target == author),
            "{result:?}"
        );
    }

    #[test]
    fn a_staged_write_rejects_data_that_a_reader_would_refuse() {
        let repo = GixFixture::new();
        let ts = 1_u64.try_into().unwrap();
        let store = Store::init(
            repo.open(),
            &commit_meta("Trail", "trail@example.com", ts, "Set up Trail"),
            |_| {},
        )
        .unwrap();
        let create = Create {
            fields: [
                (fields::KEY, Value::String("APP".into())),
                (fields::NAME, Value::String("App".into())),
                (fields::STATUS, Value::String("open".into())),
            ]
            .into(),
            body: String::new(),
            placement: None,
        };

        let result = checked_project(&store, create, OpId::of(b"author").into(), ts);

        assert!(
            matches!(result, Err(Error::StagedLog { source: trail_schema::LogError::InvalidOperation { source: trail_schema::FieldError::WrongForm { ref field, expected: fields::Form::ProjectStatus }, .. }, .. }) if field == &fields::STATUS),
            "{result:?}"
        );
        assert_eq!(
            store
                .snapshot()
                .unwrap()
                .logs(EntityType::Project)
                .unwrap()
                .len(),
            0
        );
    }
}
