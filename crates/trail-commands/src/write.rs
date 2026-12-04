use std::fmt::Display;

use trail_entity::{Project, Read, Task};
use trail_id::{EntityId, OpId};
use trail_log::{Log, ObservedConflict};
use trail_op::{EntityType, OpKind, Record, Timestamp};
use trail_payload::{Assignment, Create, Part};
use trail_schema::{Schema, UNASSIGNED};
use trail_store::{Locked, NewOperation, NewOrigin, RefObserver, Txn};
use trail_views::{State, StoreView};

use crate::{Error, IdentityConfig, Session, TaskFiles, commit_meta, hand_edits, now};

const CREATE_IDENTITY: &str = "Create identity";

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

impl<'a> From<&'a Read<Project>> for Previous<'a> {
    fn from(read: &'a Read<Project>) -> Self {
        Self {
            log: &read.log,
            conflicts: &read.entity.conflicts,
        }
    }
}

pub(crate) struct Command<'a> {
    pub ty: EntityType,
    pub change: Change<'a>,
    pub message: &'static str,
}

pub(crate) enum Change<'a> {
    Create(Create),
    Edit(Previous<'a>, Vec<Assignment>),
}

impl Change<'_> {
    fn stage(
        self,
        txn: &mut Txn<'_, '_>,
        schema: &Schema,
        ty: EntityType,
        origin: NewOrigin,
        ts: Timestamp,
    ) -> Result<EntityId, Error> {
        let (previous, ops) = match self {
            Self::Create(create) => (
                None,
                vec![(
                    OpKind::Create,
                    trail_payload::encode_create(create)?,
                    Default::default(),
                )],
            ),
            Self::Edit(previous, assignments) => {
                let assignments = assignments.into_iter().map(|assignment| {
                    let resolves = open_conflicts_for(&previous, &assignment.part()).collect();
                    let (kind, payload) = trail_payload::encode_assignment(assignment)?;
                    Ok::<_, trail_op::Error>((kind, payload, resolves))
                });
                (Some(previous.log), assignments.collect::<Result<_, _>>()?)
            }
        };
        let ops = ops
            .into_iter()
            .map(|(kind, payload, resolves)| NewOperation {
                kind,
                payload,
                origin,
                ts,
                resolves,
            })
            .collect();
        let staged = txn.append(previous.map(Log::entity), ops)?;
        validate(schema, ty, previous, staged)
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
) -> Result<EntityId, Error> {
    let entity = staged
        .first()
        .ok_or(trail_store::Error::EmptyAppend)?
        .entity();
    let old = previous
        .into_iter()
        .flat_map(|log| log.entries().iter().map(|entry| entry.record()));
    let records = old.chain(staged).cloned();
    schema
        .read_log(ty, entity, records)
        .map_err(|source| Error::StagedLog { entity, source })?;
    Ok(entity)
}

struct Author<'a, 'store> {
    id: EntityId,
    name: String,
    email: String,
    pending: Option<Txn<'a, 'store>>,
}

impl<'a, 'store> Author<'a, 'store> {
    fn load(
        config: &impl IdentityConfig,
        schema: &Schema,
        state: &State,
        lock: &'a Locked<'store>,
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
                pending: None,
            });
        }
        let user = config.user().map_err(Error::IdentityConfig)?;
        let mut txn = lock.txn(EntityType::Identity)?;
        let id = Change::Create(user.create()).stage(
            &mut txn,
            schema,
            EntityType::Identity,
            NewOrigin::CreateIdentity,
            ts,
        )?;
        Ok(Self {
            id,
            name: user.name().into(),
            email: user.email().into(),
            pending: Some(txn),
        })
    }

    fn commit_identity(
        &mut self,
        config: &impl IdentityConfig,
        observer: &mut dyn RefObserver,
        ts: Timestamp,
    ) -> Result<(), Error> {
        if let Some(pending) = self.pending.take() {
            self.commit(pending, observer, ts, CREATE_IDENTITY)?;
            config.set_identity(self.id).map_err(Error::SaveIdentity)?;
        }
        Ok(())
    }
    fn commit(
        &self,
        txn: Txn<'_, '_>,
        observer: &mut dyn RefObserver,
        ts: Timestamp,
        message: &str,
    ) -> Result<(), Error> {
        txn.commit(&commit_meta(&self.name, &self.email, ts, message), observer)?;
        Ok(())
    }
}

pub(crate) struct LockedSession<'a, C, R> {
    pub store: &'a trail_store::Store,
    pub lock: Locked<'a>,
    pub observer: &'a mut dyn RefObserver,
    pub config: &'a C,
    pub task_files: &'a mut R,
    pub schema: &'a Schema,
    pub state: State,
}

impl<C: IdentityConfig, R: TaskFiles> LockedSession<'_, C, R> {
    pub fn finish(&mut self) -> Result<StoreView, Error> {
        self.state = State::read(self.store, self.schema)?;
        let view = self.state.view()?;
        let rejected = self
            .task_files
            .write(&view, Vec::new())
            .map_err(Error::WriteTaskFiles)?;
        hand_edits::reject(rejected, true)?;
        Ok(view)
    }

    pub fn import(&mut self, edits: crate::hand_edits::Edits) -> Result<(), Error> {
        if edits.is_empty() {
            return Ok(());
        }
        let ts = now()?;
        let mut author = Author::load(self.config, self.schema, &self.state, &self.lock, ts)?;
        let mut txns = Vec::new();
        let projects = edits.projects.into_iter().map(|(id, edits)| {
            let read = self.state.project(id).ok_or(Error::Unlisted(id))?;
            Ok::<_, Error>(Change::Edit(read.into(), edits))
        });
        let tasks = edits.tasks.into_iter().map(|(id, edits)| {
            let read = self.state.task(id).ok_or(Error::Unlisted(id))?;
            Ok::<_, Error>(Change::Edit(read.into(), edits))
        });
        for (ty, changes) in [
            (
                EntityType::Project,
                projects.collect::<Result<Vec<_>, _>>()?,
            ),
            (EntityType::Task, tasks.collect::<Result<Vec<_>, _>>()?),
        ] {
            if changes.is_empty() {
                continue;
            }
            let mut txn = self.lock.txn(ty)?;
            for change in changes {
                change.stage(
                    &mut txn,
                    self.schema,
                    ty,
                    NewOrigin::ManualEdit(author.id),
                    ts,
                )?;
            }
            txns.push(txn);
        }
        author.commit_identity(self.config, self.observer, ts)?;
        for txn in txns {
            author.commit(txn, self.observer, ts, "Import hand edits")?;
        }
        self.state = State::read(self.store, self.schema)?;
        Ok(())
    }
}

impl<C: IdentityConfig, R: TaskFiles> Session<C, R> {
    pub(crate) fn lock(&mut self) -> Result<LockedSession<'_, C, R>, Error> {
        self.lock_with(|_, _| Ok(())).map(|(session, ())| session)
    }

    /// Takes the lock, runs `check`, and imports hand edits.
    pub(crate) fn lock_with<T>(
        &mut self,
        check: impl FnOnce(&trail_store::Store, &Locked<'_>) -> Result<T, Error>,
    ) -> Result<(LockedSession<'_, C, R>, T), Error> {
        let diagnostics = &self.diagnostics;
        let lock = self
            .store
            .lock(|message: &dyn Display| diagnostics.progress(message))?;
        let checked = check(&self.store, &lock)?;
        let state = State::read(&self.store, &self.schema)?;
        let mut session = LockedSession {
            store: &self.store,
            lock,
            observer: self.observer.as_mut(),
            config: &self.clone_config,
            task_files: &mut self.task_files,
            schema: &self.schema,
            state,
        };
        session.import_hand_edits()?;
        Ok((session, checked))
    }

    pub(crate) fn write(
        &mut self,
        prepare: impl for<'a> FnOnce(&'a State, &Schema, EntityId) -> Result<Command<'a>, Error>,
    ) -> Result<(EntityId, StoreView), Error> {
        let mut session = self.lock()?;
        let ts = now()?;
        let mut author = Author::load(
            session.config,
            session.schema,
            &session.state,
            &session.lock,
            ts,
        )?;
        let command = prepare(&session.state, session.schema, author.id)?;
        let mut txn = session.lock.txn(command.ty)?;
        let id = command.change.stage(
            &mut txn,
            session.schema,
            command.ty,
            NewOrigin::Command(author.id),
            ts,
        )?;

        author.commit_identity(session.config, session.observer, ts)?;
        author.commit(txn, session.observer, ts, command.message)?;

        drop(author);
        Ok((id, session.finish()?))
    }
}

#[cfg(test)]
mod tests {
    use trail_id::OpId;
    use trail_jcs::Value;
    use trail_layout::StoreRef;
    use trail_schema::fields;
    use trail_store::Store;
    use trail_testkit::GixFixture;

    use super::*;

    #[test]
    fn a_staged_write_rejects_data_that_a_reader_would_refuse() {
        let repo = GixFixture::new();
        let ts = 1_u64.try_into().unwrap();
        let store = Store::init(
            repo.open(),
            Default::default(),
            &commit_meta("Trail", "trail@example.com", ts, "Set up Trail"),
            |_| {},
            &mut (),
        )
        .unwrap();
        let lock = store.lock(|_| {}).unwrap();
        let mut txn = lock.txn(EntityType::Project).unwrap();
        let change = Change::Create(Create {
            fields: [
                (fields::KEY, Value::String("APP".into())),
                (fields::NAME, Value::String("App".into())),
                (fields::STATUS, Value::String("open".into())),
            ]
            .into(),
            body: String::new(),
            placement: None,
        });

        let result = change.stage(
            &mut txn,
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
            store.tip(StoreRef::Entity(EntityType::Project)).unwrap(),
            None
        );
    }
}
