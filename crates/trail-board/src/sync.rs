use std::{path::PathBuf, str::FromStr};

use trail_backend::{Backend, TrackingTips};
use trail_config::{ConfigMatch, PushPermit};
use trail_layout::{RemoteName, StoreRef};
use trail_op::EntityType;
use trail_opindex::{OpIndex, SaveError};
use trail_store::{Integration, MergeAuthor};

use crate::{Board, BoardRenderer, Error, IdentityConfig, now};

#[derive(Debug)]
pub struct SyncReport {
    pub remote: RemoteName,
    pub joined: bool,
    pub integrated: usize,
    pub pushed: usize,
}

pub struct Integrated {
    pub changed_refs: usize,
    pub push: Option<PushPermit>,
}

const ORDER: [EntityType; 3] = [EntityType::Identity, EntityType::Project, EntityType::Task];

impl<B: Backend<Id: FromStr>, C: IdentityConfig, R: BoardRenderer> Board<B, C, R> {
    pub fn integrate(
        &mut self,
        remote: &RemoteName,
        tracking: &TrackingTips<B::Id>,
        index_path: PathBuf,
        unsaved: impl Fn(&SaveError) + 'static,
    ) -> Result<Integrated, Error> {
        let (mut board, (permit, mut needs_push)) =
            self.lock_with(|store, _| match store.compare_config(remote, tracking)? {
                ConfigMatch::Same(permit) => Ok((permit, false)),
                ConfigMatch::Empty(permit) => Ok((permit, true)),
                ConfigMatch::Join(_) | ConfigMatch::NoStore => {
                    Err(trail_store::Error::MissingConfig.into())
                }
            })?;
        let mut index = OpIndex::load(index_path, unsaved, board.store)?;
        let mut changed_refs = 0;
        for ty in ORDER {
            let name = StoreRef::Entity(ty);
            let tip = tracking.tip(name);
            let author = || {
                let git = board.config.user()?;
                Ok(MergeAuthor {
                    name: git.name().to_owned(),
                    email: git.email().to_owned(),
                    seconds: (now()? / 1000).try_into().expect("seconds fit i64"),
                })
            };
            let result = board
                .lock
                .integrate(ty, tip, author, &mut (), board.observer)?;
            match result {
                Integration::Unchanged => {}
                Integration::Adopted(receipt)
                | Integration::FastForwarded(receipt)
                | Integration::Merged(receipt) => {
                    index.moved(board.store, ty, receipt.new)?;
                    changed_refs += 1;
                }
            }
            needs_push |= board.store.tip(name)? != tip;
        }
        board.finish()?;
        Ok(Integrated {
            changed_refs,
            push: needs_push.then_some(permit),
        })
    }
}
