use std::{collections::BTreeSet, time::SystemTime};

use trail_cache::{Cache, Projected, RowData};
use trail_entity::{Identity, Project, Read, Task, TaskConflict};
use trail_id::{EntityId, OpId};
use trail_identity_labels::IdentityNames;
use trail_object_id::ObjectId;
use trail_op::{EntityType, OpKind, Timestamp};
use trail_payload::{Assignment, Create};
use trail_schema::{Schema, UNASSIGNED};
use trail_store::{Locked, NewOperation, NewOrigin, PreparedTxn, Staging, Txn};
use trail_views::{PinnedBoard, ProjectView, StagedBoard, retry_on_doubt, warn_once};

use crate::{
    BoxError, Diagnostics, Error, IdentityConfig, Session, commit_meta, now, rules, timestamp_at,
};

pub(crate) type AuthorId<'a> = dyn FnMut() -> Result<EntityId, Error> + 'a;

pub(crate) enum Plan<C, R> {
    Write(C),
    Unchanged(R),
}

pub(crate) type TaskPlan<R> = Plan<Change, R>;

pub(crate) enum Change {
    Create(Create, Vec<Assignment>),
    Edit(TaskEdit, Vec<TaskEdit>),
}

pub(crate) struct TaskEdit {
    pub id: EntityId,
    pub conflicts: Vec<TaskConflict>,
    pub assignments: Vec<Assignment>,
}

impl Change {
    pub(crate) fn append_task(
        self,
        staging: &mut Staging<'_>,
        origin: NewOrigin,
        ts: Timestamp,
    ) -> Result<EntityId, Error> {
        match self {
            Self::Create(create, initial) => {
                let mut ops = vec![create_operation(create, origin.clone(), ts)?];
                ops.extend(task_operations(initial, &[], &origin, ts)?);
                Ok(staging.append(EntityType::Task, None, ops)?.entity())
            }
            Self::Edit(primary, carried) => {
                let id = primary.id;
                for edit in std::iter::once(primary).chain(carried) {
                    let ops = task_operations(edit.assignments, &edit.conflicts, &origin, ts)?;
                    staging.append(EntityType::Task, Some(edit.id), ops)?;
                }
                Ok(id)
            }
        }
    }
}

fn task_operations(
    assignments: Vec<Assignment>,
    conflicts: &[TaskConflict],
    origin: &NewOrigin,
    ts: Timestamp,
) -> Result<Vec<NewOperation>, Error> {
    assignments
        .into_iter()
        .map(|assignment| {
            let part = assignment.part();
            let resolves = conflicts
                .iter()
                .filter(|open| open.targets(&part))
                .map(|open| open.id)
                .collect();
            assignment_operation(assignment, resolves, origin.clone(), ts)
        })
        .collect()
}

pub(crate) fn assignment_operation(
    assignment: Assignment,
    resolves: BTreeSet<OpId>,
    origin: NewOrigin,
    ts: Timestamp,
) -> Result<NewOperation, Error> {
    let (kind, payload) = trail_payload::encode_assignment(assignment)?;
    Ok(NewOperation {
        kind: kind.into(),
        payload,
        origin,
        ts,
        resolves,
    })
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
    pub(crate) fn load_with(
        config: &dyn IdentityConfig,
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

    fn publish(
        &self,
        prepared: PreparedTxn<'_, '_>,
        ts: Timestamp,
        message: &str,
        config: &dyn IdentityConfig,
        diagnostics: &dyn Diagnostics,
    ) -> Result<(), Error> {
        let published = prepared.publish(&commit_meta(&self.name, &self.email, ts, message))?;
        let saved = if self.created {
            config.set_identity(self.id)
        } else {
            Ok(())
        };
        match published.confirm() {
            Ok(_) => saved.map_err(Error::SaveIdentity),
            Err(error) => {
                if let Err(identity) = saved {
                    diagnostics.warn(&IdentitySaveWarning(identity));
                }
                Err(error.into())
            }
        }
    }
}

fn prepare<'a, 'store>(
    txn: Txn<'a, 'store>,
    schema: &Schema,
    contains: impl Fn(EntityType, EntityId) -> bool,
) -> Result<(PreparedTxn<'a, 'store>, Vec<Projected>), Error> {
    let prepared = txn.prepare()?;
    let hints = prepared
        .staged_logs()?
        .map(|staged| {
            Projected::read_staged(schema, staged?, |kind, id| {
                contains(kind, id) || prepared.contains_staged(kind, id)
            })
            .map_err(
                |trail_entity::Error::Log { entity, source }| Error::StagedLog { entity, source },
            )
        })
        .collect::<Result<Vec<_>, Error>>()?;
    Ok((prepared, hints))
}

// The outer error can retry a plan. The inner result of publication never retries.
type WriteAttempt<R> = Result<Result<R, Error>, Error>;

pub(crate) struct WriteStage<'a, 'store> {
    staging: &'a mut Staging<'store>,
    board: Option<&'a PinnedBoard<'a>>,
    config: &'a dyn IdentityConfig,
    ts: Timestamp,
    author: Option<Author>,
}

impl<'store> WriteStage<'_, 'store> {
    fn take_author(&mut self) -> Result<Author, Error> {
        self.author.take().map_or_else(
            || {
                Author::load_with(
                    self.config,
                    |id| self.board.map_or(Ok(None), |board| Ok(board.identity(id)?)),
                    self.staging,
                    self.ts,
                )
            },
            Ok,
        )
    }

    fn author_id(&mut self) -> Result<EntityId, Error> {
        let author = self.take_author()?;
        let id = author.id;
        self.author = Some(author);
        Ok(id)
    }

    pub(crate) fn input(&mut self) -> Result<(&mut Staging<'store>, EntityId, Timestamp), Error> {
        let author = self.author_id()?;
        Ok((self.staging, author, self.ts))
    }

    pub(crate) fn project_history(
        &self,
        schema: &Schema,
        id: EntityId,
    ) -> Result<Read<Project>, Error> {
        let log = self
            .staging
            .snapshot()?
            .log(EntityType::Project, id)?
            .ok_or(Error::CacheDoubt(trail_cache::Doubt))?;
        let (id, records) = log.into_parts();
        Ok(trail_entity::project(schema, id, records)?)
    }
}

struct Writer<'a> {
    lock: Locked<'a>,
    schema: &'a Schema,
    config: &'a dyn IdentityConfig,
    diagnostics: &'a dyn Diagnostics,
}

impl Writer<'_> {
    fn staged_row<R>(
        hints: &[Projected],
        id: EntityId,
        read: impl Fn(&RowData, &str) -> Result<Option<R>, Error>,
    ) -> Result<R, Error> {
        for hint in hints {
            let row = hint.row();
            if row.id == id
                && let Some(body) = hint.body()
                && let Some(result) = read(&row.data, body)?
            {
                return Ok(result);
            }
        }
        Err(Error::MissingStagedRow(id))
    }

    fn with_board<R>(
        &mut self,
        message: &'static str,
        mut plan: impl FnMut(
            &PinnedBoard<'_>,
            &mut WriteStage<'_, '_>,
        ) -> Result<Plan<EntityId, R>, Error>,
        finish: impl Fn(&PinnedBoard<'_>, EntityId, &Author, &[Projected]) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let diagnostics = self.diagnostics;
        let warn = warn_once(|warning| diagnostics.warn(warning));
        retry_on_doubt(
            |rebuild| {
                let board =
                    PinnedBoard::locked(&self.lock, self.schema, |warning| warn(warning), rebuild)?;
                self.write_at(
                    (board.tip(), Some(&board)),
                    now()?,
                    message,
                    |stage| plan(&board, stage),
                    |id, author, hints| finish(&board, id, author, hints),
                    &warn,
                )
            },
            |error| matches!(error, Error::CacheDoubt(_)),
        )?
    }

    fn write_at<P, R>(
        &mut self,
        (tip, board): (ObjectId, Option<&PinnedBoard<'_>>),
        ts: Timestamp,
        message: &'static str,
        plan: impl FnOnce(&mut WriteStage<'_, '_>) -> Result<Plan<P, R>, Error>,
        finish: impl FnOnce(P, &Author, &[Projected]) -> Result<R, Error>,
        warn: impl Fn(&(dyn std::error::Error + 'static)),
    ) -> WriteAttempt<R> {
        let mut txn = self.lock.txn_at(tip)?;
        let mut stage = WriteStage {
            staging: txn.staging(),
            board,
            config: self.config,
            ts,
            author: None,
        };
        let staged = match plan(&mut stage)? {
            Plan::Write(staged) => staged,
            Plan::Unchanged(result) => return Ok(Ok(result)),
        };
        let author = stage.take_author()?;
        let (prepared, hints) = prepare(txn, self.schema, |kind, id| {
            board.is_some_and(|board| board.contains(kind, id))
        })?;
        let result = finish(staged, &author, &hints)?;
        let published = author.publish(prepared, ts, message, self.config, self.diagnostics);
        Ok(published.map(|()| {
            // A checked cache is optional after the Git publication succeeds.
            if let Err(error) =
                Cache::refresh(&self.lock, self.schema, hints, |warning| warn(warning))
            {
                warn(&error);
            }
            result
        }))
    }
}

impl<C: IdentityConfig> Session<C> {
    fn writer(&self) -> Result<Writer<'_>, Error> {
        let diagnostics = self.diagnostics.as_ref();
        Ok(Writer {
            lock: self.store.lock(|message| diagnostics.progress(message))?,
            schema: &self.schema,
            config: &self.clone_config,
            diagnostics,
        })
    }

    pub(crate) fn write_task<R>(
        &self,
        origin: fn(EntityId) -> NewOrigin,
        message: &'static str,
        mut plan: impl FnMut(&PinnedBoard<'_>, &Schema, &mut AuthorId<'_>) -> Result<TaskPlan<R>, Error>,
        result: impl Fn(
            &StagedBoard<'_, '_>,
            &Task,
            Option<(EntityId, IdentityNames<'_>)>,
        ) -> Result<R, trail_views::Error>,
    ) -> Result<R, Error> {
        self.writer()?.with_board(
            message,
            |board, stage| match plan(board, &self.schema, &mut || stage.author_id())? {
                Plan::Write(mut change) => {
                    change.store_citations(board)?;
                    let (staging, author, ts) = stage.input()?;
                    let id = change.append_task(staging, origin(author), ts)?;
                    Ok(Plan::Write(id))
                }
                Plan::Unchanged(result) => Ok(Plan::Unchanged(result)),
            },
            |board, id, author, hints| {
                let after = board.with_staged_tasks(hints);
                Writer::staged_row(hints, id, |row, body| {
                    let RowData::Task(task) = row else {
                        return Ok(None);
                    };
                    let task = task.as_ref().clone().into_task(id, body.to_owned());
                    rules::check(&self.schema, board, &after, &task)?;
                    for hint in hints {
                        let row = hint.row();
                        if row.id != id
                            && let RowData::Task(task) = &row.data
                        {
                            let carried = task.as_ref().clone().into_task(row.id, String::new());
                            rules::check(&self.schema, board, &after, &carried)?;
                        }
                    }
                    Ok(Some(result(&after, &task, author.new_name())?))
                })
            },
        )
    }

    pub(crate) fn write_project(
        &self,
        message: &'static str,
        plan: impl FnMut(
            &PinnedBoard<'_>,
            &mut WriteStage<'_, '_>,
        ) -> Result<Plan<EntityId, ProjectView>, Error>,
    ) -> Result<ProjectView, Error> {
        self.writer()?.with_board(message, plan, |_, id, _, hints| {
            Writer::staged_row(hints, id, |row, body| {
                Ok(match row {
                    RowData::Project(project) => {
                        Some(ProjectView::from_row(id, project, body.to_owned()))
                    }
                    _ => None,
                })
            })
        })
    }

    /// Imports must not create cache files unless the destination changes.
    pub(crate) fn write_empty<R>(
        &self,
        stage: impl FnOnce(&mut Staging<'_>, EntityId, Timestamp) -> Result<R, Error>,
    ) -> Result<Option<R>, Error> {
        let captured = SystemTime::now();
        let mut writer = self.writer()?;
        let head = writer.lock.head()?;
        if !head.snapshot()?.is_empty() {
            return Ok(None);
        }
        writer.write_at(
            (head.tip(), None),
            timestamp_at(captured)?,
            "Import legacy tasks",
            |plan| {
                let (staging, author, ts) = plan.input()?;
                Ok(Plan::Write(stage(staging, author, ts)?))
            },
            |result, _, _| Ok(Some(result)),
            |warning| self.diagnostics.warn(warning),
        )?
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
        let board = PinnedBoard::locked(&lock, &schema, |_| {}, false).unwrap();
        let mut txn = lock.txn_at(board.tip()).unwrap();
        append_create(
            txn.staging(),
            EntityType::Project,
            create,
            NewOrigin::Command(author),
            ts,
        )?;
        prepare(txn, &schema, |kind, id| board.contains(kind, id))?;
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
        let attempts = std::cell::Cell::new(0);
        let mut writer = Writer {
            lock: store.lock(|_| {}).unwrap(),
            schema: &schema,
            config: &Config,
            diagnostics: &(),
        };
        let create =
            trail_project::Draft::new("APP".parse().unwrap(), "App".parse().unwrap(), None, None)
                .create();

        let id = writer
            .with_board(
                "Test write",
                |_, stage| {
                    let (staging, author, ts) = stage.input()?;
                    Ok(Plan::Write(append_create(
                        staging,
                        EntityType::Project,
                        create.clone(),
                        NewOrigin::Command(author),
                        ts,
                    )?))
                },
                |_, _, author, _| {
                    assert_eq!(store.tip().unwrap(), before);
                    let attempt = attempts.get() + 1;
                    attempts.set(attempt);
                    if attempt == 1 {
                        return Err(trail_views::Error::from(trail_cache::Doubt).into());
                    }
                    Ok(author.id)
                },
            )
            .unwrap();

        assert_eq!(attempts.get(), 2);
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
            location: None,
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
