use std::{cell::Cell, fmt::Display, rc::Rc, sync::Arc};

use trail_backend::Backend;
use trail_commands::{BoardRenderer, Notice, Session, SyncReport};
use trail_git_config::PruneExpireWarning;
use trail_layout::RemoteName;
use trail_opindex::SaveError;
use trail_repo_check::Checked;
use trail_store::Store;
use trail_transport::PushRef;

use crate::{Error, Git, GitClone, index_path, recorder};

pub fn sync<R: BoardRenderer>(
    checked: Checked,
    renderer: R,
    requested: Option<RemoteName>,
    waiting: impl Fn(&dyn Display) + 'static,
    unsaved: impl Fn(&SaveError) + 'static,
    warn: impl FnOnce(Option<PruneExpireWarning>),
    notices: impl FnOnce(Vec<Notice>),
) -> Result<SyncReport, Error> {
    let checked = Arc::new(checked);
    let settings = trail_git_config::read(&checked)?;
    let name = match requested {
        Some(name) => name,
        None => settings
            .remote
            .as_deref()
            .unwrap_or("origin")
            .parse()
            .map_err(Error::RemoteName)?,
    };
    warn(settings.prune_expire_warning);
    let remote = trail_git_config::remote(&checked, &name)?;
    trail_transport::fetch(&remote, settings.durability)?;
    let backend = Git::open(&checked, settings.durability)?;
    let tracking = backend.tracking_tips(&name)?;
    let (store, joined) = Store::open_or_join(backend, &name, &tracking, &waiting, &mut ())?;
    let warned = Cell::new(false);
    let unsaved = Rc::new(move |error: &SaveError| {
        if !warned.replace(true) {
            unsaved(error);
        }
    });
    let observer = recorder(&checked, {
        let unsaved = Rc::clone(&unsaved);
        move |error| unsaved(error)
    });
    let clone = GitClone {
        checked: Arc::clone(&checked),
        durability: settings.durability,
    };
    let mut session = Session::open(store, clone, renderer, waiting).observing(observer);
    let integrated = session.integrate(&name, &tracking, index_path(&checked), move |error| {
        unsaved(error)
    });
    notices(session.take_notices());
    let integrated = integrated?;
    let mut pushed = 0;
    if let Some(permit) = integrated.push {
        let report = trail_transport::push(&remote, permit)?;
        if report
            .refs
            .iter()
            .any(|status| matches!(status, PushRef::Refused { .. }))
        {
            return Err(Error::PushRejected {
                remote: name,
                report,
            });
        }
        pushed = report
            .refs
            .iter()
            .filter(|status| matches!(status, PushRef::Updated(_)))
            .count();
    }
    Ok(SyncReport {
        remote: name,
        joined,
        integrated: integrated.changed_refs,
        pushed,
    })
}
