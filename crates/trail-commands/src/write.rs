use std::collections::BTreeMap;

#[cfg(test)]
mod tests;

use trail_backend::Backend;
use trail_id::{EntityId, OpId};
use trail_log::Log;
use trail_op::{CanonicalObject, EntityType, OpKind, Record, Source};
use trail_payload::{Assignment, Create, Part, Resolution, Resolve, Target};
use trail_store::{Locked, NewOperation, RefObserver, Txn};
use trail_vocab::Vocabulary;

use crate::{
    Error, IdentityConfig, Notice, Session, StoreView, TaskFiles, commit_meta,
    hand_edits::HeldFiles,
    now,
    state::{Entity, State, task_label, text},
};

const CREATE_IDENTITY: &str = "Create identity";

pub(crate) struct Command<'a> {
    pub ty: EntityType,
    pub change: Change<'a>,
    pub message: &'static str,
}

pub(crate) enum Change<'a> {
    Create(Create),
    Edit(&'a Entity, EntityEdits),
}

#[derive(Default)]
pub(crate) struct EntityEdits {
    pub assignments: Vec<Assignment>,
    pub notes: BTreeMap<OpId, Vec<Target>>,
}

#[derive(Clone, Copy)]
struct EditAccess<'a> {
    state: &'a State,
    held: &'a HeldFiles,
}

impl Change<'_> {
    fn stage<B: Backend>(
        self,
        txn: &mut Txn<'_, '_, B>,
        ty: EntityType,
        author: Option<EntityId>,
        ts: u64,
        source: Source,
        access: EditAccess<'_>,
    ) -> Result<EntityId, Error> {
        let (previous, ops) = match self {
            Self::Create(create) => (
                None,
                vec![(
                    OpKind::Create,
                    trail_payload::encode_create(create)?,
                    Vec::new(),
                )],
            ),
            Self::Edit(entity, edits) => {
                if ty == EntityType::Task {
                    let id = entity.log.entity();
                    access.held.refuse(id, "change task", || {
                        task_label(id, &access.state.task_keys()).full()
                    })?;
                }
                let assignments = edits.assignments.into_iter().map(|assignment| {
                    let mut resolves: Vec<_> =
                        open_conflicts_for(entity, &assignment.part()).collect();
                    resolves.sort_unstable();
                    let (kind, payload) = encode(assignment)?;
                    Ok::<_, trail_op::Error>((kind, payload, resolves))
                });
                let notes = edits.notes.into_iter().map(|(id, targets)| {
                    let resolve = Resolve {
                        parents: Vec::new(),
                        resolution: Resolution::Closes(targets),
                    };
                    Ok((
                        OpKind::Resolve,
                        trail_payload::encode_resolve(&resolve)?,
                        vec![id],
                    ))
                });
                (
                    Some(&entity.log),
                    assignments.chain(notes).collect::<Result<_, _>>()?,
                )
            }
        };
        let ops = ops
            .into_iter()
            .map(|(kind, payload, resolves)| NewOperation {
                entity_type: ty,
                kind,
                payload,
                author,
                source: source.clone(),
                ts,
                resolves,
                meta: None,
            })
            .collect();
        let staged = txn.append(previous.map(Log::entity), ops)?;
        validate(ty, previous, staged)
    }
}

pub(crate) fn open_conflicts_for<'a>(
    entity: &'a Entity,
    part: &'a Part,
) -> impl Iterator<Item = OpId> + 'a {
    let own = entity.log.entity();
    entity
        .projection
        .open_conflicts
        .iter()
        .filter(move |open| {
            open.conflict
                .targets
                .iter()
                .any(|target| target.entity == own && &target.part == part)
        })
        .map(|open| open.id)
}

fn encode(assignment: Assignment) -> Result<(OpKind, CanonicalObject), trail_op::Error> {
    Ok(match assignment {
        Assignment::Field { field, value } => (
            OpKind::SetField,
            trail_payload::encode_set_field(field, value)?,
        ),
        Assignment::Body(body) => (OpKind::SetBody, trail_payload::encode_set_body(body)?),
        Assignment::Relation { relation, held } => (
            if held {
                OpKind::AddRelation
            } else {
                OpKind::RemoveRelation
            },
            trail_payload::encode_relation(relation)?,
        ),
        Assignment::Placement(_) => unreachable!("task moves are not supported yet"),
    })
}

fn validate(ty: EntityType, previous: Option<&Log>, staged: &[Record]) -> Result<EntityId, Error> {
    let entity = staged[0].entity();
    let ty = ty
        .as_str()
        .parse()
        .expect("known entity type names are valid");
    let old = previous
        .into_iter()
        .flat_map(|log| log.entries().iter().map(|entry| entry.record()));
    let records = old.chain(staged).cloned();
    Log::new(&ty, records).map_err(|source| Error::Log { entity, source })?;
    Ok(entity)
}

struct Author<'a, 'store, B: Backend> {
    id: EntityId,
    name: String,
    email: String,
    pending: Option<Txn<'a, 'store, B>>,
}

impl<'a, 'store, B: Backend> Author<'a, 'store, B> {
    fn load(
        config: &impl IdentityConfig,
        access: EditAccess<'_>,
        lock: &'a Locked<'store, B>,
        ts: u64,
    ) -> Result<Self, Error> {
        if let Some(id) = config.identity().map_err(Error::IdentityConfig)? {
            let projection = &access
                .state
                .identities
                .get(&id)
                .ok_or(Error::MissingIdentity(id))?
                .projection;
            let (name, email) = match text(projection, "name") {
                Some(name) => (
                    name.to_owned(),
                    text(projection, "email").unwrap_or_default().to_owned(),
                ),
                None => {
                    let user = config.user().map_err(Error::IdentityConfig)?;
                    (user.name().to_owned(), user.email().to_owned())
                }
            };
            return Ok(Self {
                id,
                name,
                email,
                pending: None,
            });
        }
        let user = config.user().map_err(Error::IdentityConfig)?;
        let mut txn = lock.txn(EntityType::Identity)?;
        let id = Change::Create(user.create()).stage(
            &mut txn,
            EntityType::Identity,
            None,
            ts,
            Source::Command,
            access,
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
        observer: &mut dyn RefObserver<B::Id>,
        ts: u64,
    ) -> Result<(), Error> {
        if let Some(pending) = self.pending.take() {
            self.commit(pending, observer, ts, CREATE_IDENTITY)?;
            config.set_identity(self.id).map_err(Error::SaveIdentity)?;
        }
        Ok(())
    }
    fn commit(
        &self,
        txn: Txn<'_, '_, B>,
        observer: &mut dyn RefObserver<B::Id>,
        ts: u64,
        message: &str,
    ) -> Result<(), Error> {
        txn.commit(&commit_meta(&self.name, &self.email, ts, message), observer)?;
        Ok(())
    }
}

pub(crate) struct LockedSession<'a, B: Backend, C, R> {
    pub store: &'a trail_store::Store<B>,
    pub lock: Locked<'a, B>,
    pub observer: &'a mut dyn RefObserver<B::Id>,
    pub config: &'a C,
    pub task_files: &'a mut R,
    pub vocabulary: &'a Vocabulary,
    pub notices: &'a mut Vec<Notice>,
    pub state: State,
    pub held: HeldFiles,
}

impl<B: Backend, C: IdentityConfig, R: TaskFiles> LockedSession<'_, B, C, R> {
    fn edit_access(&self) -> EditAccess<'_> {
        EditAccess {
            state: &self.state,
            held: &self.held,
        }
    }

    pub fn finish(&mut self) -> Result<StoreView, Error> {
        self.state = State::read(self.store)?;
        let view = self.state.view();
        self.task_files
            .write(&view)
            .map_err(Error::WriteTaskFiles)?;
        Ok(view)
    }

    pub fn import(&mut self, edits: crate::hand_edits::Edits) -> Result<(), Error> {
        if edits.is_empty() {
            return Ok(());
        }
        let ts = now()?;
        let mut author = Author::load(self.config, self.edit_access(), &self.lock, ts)?;
        let mut txns = Vec::new();
        for (ty, group) in [
            (EntityType::Identity, edits.identities),
            (EntityType::Project, edits.projects),
            (EntityType::Task, edits.tasks),
        ] {
            if group.is_empty() {
                continue;
            }
            let pending = if ty == EntityType::Identity {
                author.pending.take()
            } else {
                None
            };
            let uses_pending = pending.is_some();
            let mut txn = match pending {
                Some(txn) => txn,
                None => self.lock.txn(ty)?,
            };
            for (entity, edits) in group {
                let existing = self
                    .state
                    .entity(ty, entity)
                    .expect("planned file edit has an existing entity");
                Change::Edit(existing, edits).stage(
                    &mut txn,
                    ty,
                    Some(author.id),
                    ts,
                    Source::ManualEdit,
                    self.edit_access(),
                )?;
            }
            if uses_pending {
                author.pending = Some(txn);
            } else {
                txns.push(txn);
            }
        }
        author.commit_identity(self.config, self.observer, ts)?;
        for txn in txns {
            author.commit(txn, self.observer, ts, "Import hand edits")?;
        }
        self.state = State::read(self.store)?;
        Ok(())
    }
}

impl<B: Backend, C: IdentityConfig, R: TaskFiles> Session<B, C, R> {
    pub(crate) fn lock(&mut self) -> Result<LockedSession<'_, B, C, R>, Error> {
        self.lock_with(|_, _| Ok(())).map(|(session, ())| session)
    }

    pub(crate) fn lock_with<T>(
        &mut self,
        check: impl FnOnce(&trail_store::Store<B>, &Locked<'_, B>) -> Result<T, Error>,
    ) -> Result<(LockedSession<'_, B, C, R>, T), Error> {
        self.lock_before(check, true)
    }

    pub(crate) fn lock_for_read(&mut self) -> Result<LockedSession<'_, B, C, R>, Error> {
        self.lock_before(|_, _| Ok(()), false)
            .map(|(session, ())| session)
    }

    fn lock_before<T>(
        &mut self,
        check: impl FnOnce(&trail_store::Store<B>, &Locked<'_, B>) -> Result<T, Error>,
        warn: bool,
    ) -> Result<(LockedSession<'_, B, C, R>, T), Error> {
        let lock = self.store.lock(&self.waiting)?;
        let checked = check(&self.store, &lock)?;
        let state = State::read(&self.store)?;
        let mut session = LockedSession {
            store: &self.store,
            lock,
            observer: self.observer.as_mut(),
            config: &self.clone_config,
            task_files: &mut self.task_files,
            vocabulary: &self.vocabulary,
            notices: &mut self.notices,
            state,
            held: Default::default(),
        };
        session.import_hand_edits()?;
        if warn {
            session.held.note_all(session.notices, None);
        }
        Ok((session, checked))
    }

    pub(crate) fn write(
        &mut self,
        prepare: impl for<'a> FnOnce(&'a State, &Vocabulary, EntityId) -> Result<Command<'a>, Error>,
    ) -> Result<(EntityId, StoreView), Error> {
        let mut session = self.lock()?;
        let ts = now()?;
        let mut author = Author::load(session.config, session.edit_access(), &session.lock, ts)?;
        let command = prepare(&session.state, session.vocabulary, author.id)?;
        let mut txn = session.lock.txn(command.ty)?;
        let staged = command.change.stage(
            &mut txn,
            command.ty,
            Some(author.id),
            ts,
            Source::Command,
            session.edit_access(),
        );
        if let Err(Error::HeldEdit { path, .. }) = &staged {
            session.notices.retain(
                |notice| !matches!(notice, Notice::Held { path: warned, .. } if warned == path),
            );
        }
        let id = staged?;

        author.commit_identity(session.config, session.observer, ts)?;
        author.commit(txn, session.observer, ts, command.message)?;

        drop(author);
        Ok((id, session.finish()?))
    }
}
