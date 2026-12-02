use trail_backend::Backend;
use trail_id::EntityId;
use trail_log::Log;
use trail_op::{CanonicalObject, EntityType, OpKind, Record, Source};
use trail_payload::Create;
use trail_store::{Locked, NewOperation, Txn};

use crate::{
    Board, BoardRenderer, BoardView, Error, IdentityConfig, commit_meta, now,
    state::{State, text},
};

const CREATE_IDENTITY: &str = "Create identity";

pub(crate) struct Command<'a> {
    pub ty: EntityType,
    pub previous: Option<&'a Log>,
    pub ops: Vec<(OpKind, CanonicalObject)>,
    pub message: &'static str,
}

impl Command<'_> {
    pub fn create(
        ty: EntityType,
        create: Create,
        message: &'static str,
    ) -> Result<Self, trail_op::Error> {
        Ok(Self {
            ty,
            previous: None,
            ops: vec![(OpKind::Create, trail_payload::encode_create(create)?)],
            message,
        })
    }

    fn stage<B: Backend>(
        self,
        txn: &mut Txn<'_, '_, B>,
        author: Option<EntityId>,
        ts: u64,
    ) -> Result<EntityId, Error> {
        let ops = self
            .ops
            .into_iter()
            .map(|(kind, payload)| NewOperation {
                entity_type: self.ty,
                kind,
                payload,
                author,
                source: Source::Command,
                ts,
                resolves: vec![],
                meta: None,
            })
            .collect();
        let staged = txn.append(self.previous.map(Log::entity), ops)?;
        validate(self.ty, self.previous, staged)
    }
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

fn author<'a, 'store, B: Backend>(
    config: &impl IdentityConfig,
    state: &State,
    lock: &'a Locked<'store, B>,
    ts: u64,
) -> Result<Author<'a, 'store, B>, Error> {
    if let Some(id) = config.identity().map_err(Error::IdentityConfig)? {
        let projection = &state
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
        return Ok(Author {
            id,
            name,
            email,
            pending: None,
        });
    }
    let user = config.user().map_err(Error::IdentityConfig)?;
    let command = Command::create(EntityType::Identity, user.create(), CREATE_IDENTITY)?;
    let mut txn = lock.txn(EntityType::Identity)?;
    let id = command.stage(&mut txn, None, ts)?;
    Ok(Author {
        id,
        name: user.name().into(),
        email: user.email().into(),
        pending: Some(txn),
    })
}

impl<B: Backend, C: IdentityConfig, R: BoardRenderer> Board<B, C, R> {
    pub(crate) fn write(
        &mut self,
        prepare: impl for<'a> FnOnce(
            &'a State,
            &trail_vocab::Vocabulary,
            EntityId,
        ) -> Result<Command<'a>, Error>,
    ) -> Result<(EntityId, BoardView), Error> {
        let lock = self.store.lock(&self.waiting)?;
        self.renderer.before_write().map_err(Error::CheckRender)?;
        let ts = now()?;
        let state = State::read(&self.store)?;
        let author = author(&self.clone_config, &state, &lock, ts)?;
        let command = prepare(&state, &self.vocabulary, author.id)?;
        let mut txn = lock.txn(command.ty)?;
        let message = command.message;
        let id = command.stage(&mut txn, Some(author.id), ts)?;

        if let Some(pending) = author.pending {
            let meta = commit_meta(&author.name, &author.email, ts, CREATE_IDENTITY);
            pending.commit(&meta, self.observer.as_mut())?;
            self.clone_config
                .set_identity(author.id)
                .map_err(Error::SaveIdentity)?;
        }
        let meta = commit_meta(&author.name, &author.email, ts, message);
        txn.commit(&meta, self.observer.as_mut())?;

        let view = State::read(&self.store)?.view();
        self.renderer.after_write(&view).map_err(Error::Render)?;
        Ok((id, view))
    }
}
