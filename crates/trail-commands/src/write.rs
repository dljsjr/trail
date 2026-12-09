use std::{collections::BTreeMap, fmt::Display, rc::Rc};

use trail_entity::{Read, Task};
use trail_id::{EntityId, OpId};
use trail_log::{Log, ObservedConflict};
use trail_op::{EntityType, OpKind, OrderedRecords, Record, Timestamp};
use trail_payload::{Assignment, Create, Part};
use trail_schema::{CheckedLog, LogError, Schema, UNASSIGNED};
use trail_store::{Locked, NewOperation, NewOrigin, Receipt, RefObserver, Staging, Txn};
use trail_views::{State, StoreView};

use crate::{BoxError, Diagnostics, Error, IdentityConfig, Session, commit_meta, now, rules};

/// What a change to a task or a project builds on.
pub(crate) struct Previous<'a> {
    pub log: &'a Log,
    pub conflicts: &'a [ObservedConflict],
}

impl<'a> From<&'a Read<Task>> for Previous<'a> {
    fn from(read: &'a Read<Task>) -> Self {
        Self {
            log: &read.log,
            conflicts: &read.entity.conflicts,
        }
    }
}

pub(crate) type AuthorId<'a> = dyn FnMut() -> Result<EntityId, Error> + 'a;

pub(crate) struct Command<'a> {
    pub ty: EntityType,
    pub change: Change<'a>,
    pub message: &'static str,
}

pub(crate) enum Change<'a> {
    Create(Create, Vec<Assignment>),
    Edit(Previous<'a>, Vec<Assignment>),
}

impl Change<'_> {
    pub(crate) fn stage(
        self,
        staging: &mut Staging<'_>,
        schema: &Schema,
        ty: EntityType,
        origin: NewOrigin,
        ts: Timestamp,
    ) -> Result<Log, Error> {
        let mut ops = Vec::new();
        let (previous, assignments) = match self {
            Self::Create(create, initial) => {
                ops.push((
                    OpKind::Create,
                    trail_payload::encode_create(create)?,
                    Default::default(),
                ));
                (None, initial)
            }
            Self::Edit(previous, assignments) => (Some(previous), assignments),
        };
        for assignment in assignments {
            let resolves = previous.as_ref().map_or_else(Default::default, |previous| {
                open_conflicts_for(previous, &assignment.part()).collect()
            });
            let (kind, payload) = trail_payload::encode_assignment(assignment)?;
            ops.push((kind, payload, resolves));
        }
        let previous = previous.map(|previous| previous.log);
        let ops = ops
            .into_iter()
            .map(|(kind, payload, resolves)| NewOperation {
                kind,
                payload,
                origin: origin.clone(),
                ts,
                resolves,
            })
            .collect();
        let staged = staging.append(ty, previous.map(Log::entity), ops)?;
        let log = validate(schema, ty, previous, staged)?;
        let entity = log.log().entity();
        log.check_references(|kind, id| staging.contains(kind, id))
            .map_err(|source| Error::StagedLog { entity, source })
    }
}

fn open_conflicts_for<'a>(
    previous: &Previous<'a>,
    part: &'a Part,
) -> impl Iterator<Item = OpId> + 'a {
    previous
        .conflicts
        .iter()
        .filter(move |open| open.targets(part))
        .map(|open| open.id)
}

fn validate(
    schema: &Schema,
    ty: EntityType,
    previous: Option<&Log>,
    staged: &[Record],
) -> Result<CheckedLog, Error> {
    let entity = staged
        .first()
        .ok_or(trail_store::Error::EmptyAppend)?
        .entity();
    let old = previous
        .into_iter()
        .flat_map(|log| log.entries().iter().map(|entry| entry.record()));
    OrderedRecords::new(old.chain(staged).cloned())
        .map_err(LogError::from)
        .and_then(|records| schema.read_log(ty, entity, records))
        .map_err(|source| Error::StagedLog { entity, source })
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
        schema: &Schema,
        state: &State,
        staging: &mut Staging<'_>,
        ts: Timestamp,
    ) -> Result<Self, Error> {
        if let Some(id) = config.identity().map_err(Error::IdentityConfig)? {
            if id == UNASSIGNED {
                return Err(Error::ReservedAuthor);
            }
            let identity = &state.identity(id).ok_or(Error::MissingIdentity(id))?.entity;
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
        let id = Change::Create(user.create(), Vec::new())
            .stage(
                staging,
                schema,
                EntityType::Identity,
                NewOrigin::CreateIdentity,
                ts,
            )?
            .entity();
        Ok(Self {
            id,
            name: user.name().into(),
            email: user.email().into(),
            created: true,
        })
    }

    pub(crate) fn commit(
        &self,
        txn: Txn<'_, '_>,
        config: &impl IdentityConfig,
        observer: &mut dyn RefObserver,
        ts: Timestamp,
        message: &str,
        diagnostics: &dyn Diagnostics,
    ) -> Result<Receipt, Error> {
        let published = txn.commit(&commit_meta(&self.name, &self.email, ts, message))?;
        let saved = if self.created {
            config.set_identity(self.id)
        } else {
            Ok(())
        };
        match published.confirm(observer) {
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

pub(crate) struct LockedSession<'a, C> {
    pub store: &'a trail_store::Store,
    pub lock: Locked<'a>,
    pub observer: &'a mut dyn RefObserver,
    pub config: &'a C,
    pub schema: &'a Schema,
    pub state: State,
}

impl<C: IdentityConfig> Session<C> {
    pub(crate) fn lock(&mut self) -> Result<LockedSession<'_, C>, Error> {
        self.lock_with(|_, _| Ok(())).map(|(session, ())| session)
    }

    /// Takes the lock and runs `check` before reading the current state.
    pub(crate) fn lock_with<T>(
        &mut self,
        check: impl FnOnce(&trail_store::Store, &Locked<'_>) -> Result<T, Error>,
    ) -> Result<(LockedSession<'_, C>, T), Error> {
        let diagnostics = &self.diagnostics;
        let lock = self
            .store
            .lock(|message: &dyn Display| diagnostics.progress(message))?;
        let checked = check(&self.store, &lock)?;
        let state = State::read(&self.store, &self.schema)?;
        Ok((
            LockedSession {
                store: &self.store,
                lock,
                observer: self.observer.as_mut(),
                config: &self.clone_config,
                schema: &self.schema,
                state,
            },
            checked,
        ))
    }

    pub(crate) fn write(
        &mut self,
        prepare: impl for<'a> FnOnce(
            &'a State,
            &Schema,
            &mut AuthorId<'_>,
        ) -> Result<Command<'a>, Error>,
    ) -> Result<(EntityId, StoreView), Error> {
        let diagnostics = Rc::clone(&self.diagnostics);
        let mut session = self.lock()?;
        let ts = now()?;
        let mut txn = session.lock.txn()?;
        let load_author = |staging: &mut Staging<'_>, cached: Option<Author>| {
            cached.map_or_else(
                || Author::load(session.config, session.schema, &session.state, staging, ts),
                Ok,
            )
        };
        let mut cached = None;
        let command = prepare(&session.state, session.schema, &mut || {
            let author = load_author(txn.staging(), cached.take())?;
            let id = author.id;
            cached = Some(author);
            Ok(id)
        })?;
        if let Change::Edit(previous, assignments) = &command.change
            && assignments.is_empty()
        {
            return Ok((previous.log.entity(), session.state.view(session.schema)?));
        }
        let author = load_author(txn.staging(), cached)?;
        let log = command.change.stage(
            txn.staging(),
            session.schema,
            command.ty,
            NewOrigin::Command(author.id),
            ts,
        )?;

        let id = log.entity();
        if command.ty == EntityType::Task {
            let after = BTreeMap::from([(id, Task::from_log(session.schema, &log)?)]);
            if let Some((_, refusal)) = rules::introduced(session.schema, &session.state, &after)?
                .into_iter()
                .next()
            {
                return Err(refusal.into());
            }
        }

        author.commit(
            txn,
            session.config,
            session.observer,
            ts,
            command.message,
            diagnostics.as_ref(),
        )?;
        let view = State::read(session.store, session.schema)?.view(session.schema)?;
        Ok((id, view))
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

    #[test]
    fn a_staged_write_refuses_a_reference_to_an_identity_outside_the_transaction() {
        let repo = GixFixture::new();
        let ts = Timestamp::EPOCH;
        let store = Store::init(
            repo.open(),
            &commit_meta("Trail", "trail@example.com", ts, "Set up Trail"),
            |_| {},
            &mut (),
        )
        .unwrap();
        let mut lock = store.lock(|_| {}).unwrap();
        let mut txn = lock.txn().unwrap();
        let change = Change::Create(
            trail_project::Draft::new("APP".parse().unwrap(), "App".parse().unwrap(), None, None)
                .create(),
            Vec::new(),
        );
        let author = OpId::of(b"missing author").into();

        let result = change.stage(
            txn.staging(),
            &Schema::format_1(),
            EntityType::Project,
            NewOrigin::Command(author),
            ts,
        );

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
            &mut (),
        )
        .unwrap();
        let mut lock = store.lock(|_| {}).unwrap();
        let mut txn = lock.txn().unwrap();
        let change = Change::Create(
            Create {
                fields: [
                    (fields::KEY, Value::String("APP".into())),
                    (fields::NAME, Value::String("App".into())),
                    (fields::STATUS, Value::String("open".into())),
                ]
                .into(),
                body: String::new(),
                placement: None,
            },
            Vec::new(),
        );

        let result = change.stage(
            txn.staging(),
            &Schema::format_1(),
            EntityType::Project,
            NewOrigin::Command(OpId::of(b"author").into()),
            ts,
        );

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
