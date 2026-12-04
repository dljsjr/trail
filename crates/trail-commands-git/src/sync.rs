use std::{cell::Cell, fmt::Display, rc::Rc, sync::Arc};

use trail_commands::{Session, SyncReport, SyncSource, TaskFiles};
use trail_git_config::{PruneExpireWarning, SyncRemotes};
use trail_layout::{RemoteName, StoreRef};
use trail_opindex::SaveError;
use trail_repo_check::Checked;
use trail_store::Store;
use trail_transport::PushRef;

use crate::{Error, Git, GitClone, index_path, recorder};

/// Brings in the changes of `from`, or of every remote in `trail.fetch`
/// without one, and with `publish` shares the result with `trail.push`.
pub fn sync<R: TaskFiles>(
    checked: Checked,
    task_files: R,
    from: Option<RemoteName>,
    publish: bool,
    waiting: impl Fn(&dyn Display) + 'static,
    unsaved: impl Fn(&SaveError) + 'static,
    warn: impl FnOnce(Option<PruneExpireWarning>),
) -> Result<SyncReport, Error> {
    let checked = Arc::new(checked);
    let settings = trail_git_config::read(&checked)?;
    let SyncRemotes {
        fetch,
        also_fetch,
        push,
    } = trail_git_config::sync_remotes(&checked)?;
    let (first, others) = match from {
        Some(remote) => (remote, Vec::new()),
        None => (fetch, also_fetch),
    };
    let fetch: Vec<_> = std::iter::once(first.clone()).chain(others).collect();
    let push = publish.then_some(push);
    warn(settings.prune_expire_warning);
    // The remote to push to is fetched even if its changes aren't brought in:
    // its data must be compared before anything is pushed to it.
    let compared = push.iter().filter(|push| !fetch.contains(push));
    let remotes = fetch
        .iter()
        .chain(compared)
        .map(|name| trail_git_config::remote(&checked, name))
        .collect::<Result<Vec<_>, _>>()?;
    for remote in &remotes {
        trail_transport::fetch(remote, settings.durability)?;
    }
    let backend = Git::open(&checked, settings.durability)?;
    let source = |name: &RemoteName| -> Result<SyncSource, Error> {
        Ok(SyncSource {
            remote: name.clone(),
            tracking: backend.tracking_tips(name)?,
        })
    };
    let sources = fetch.iter().map(source).collect::<Result<Vec<_>, _>>()?;
    let destination = push.as_ref().map(source).transpose()?;
    // A repository without Trail data joins the first remote that has some.
    let joining = match sources
        .iter()
        .find(|source| source.tracking.tip(StoreRef::Config).is_some())
    {
        Some(source) => source.remote.clone(),
        None => first,
    };
    let tracking = backend.tracking_tips(&joining)?;
    let (store, joined) = Store::open_or_join(backend, &joining, &tracking, &waiting, &mut ())?;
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
    let mut session = Session::open(store, clone, task_files, waiting).observing(observer);
    let integrated = session.integrate(
        &sources,
        destination.as_ref(),
        index_path(&checked),
        move |error| unsaved(error),
    )?;
    let mut pushed = 0;
    if let Some(permit) = integrated.push {
        let remote = trail_git_config::remote(&checked, permit.remote())?;
        let report = trail_transport::push(&remote, permit)?;
        if report
            .refs
            .iter()
            .any(|status| matches!(status, PushRef::Refused { .. }))
        {
            return Err(Error::PushRejected {
                remote: remote.name().clone(),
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
        fetched: fetch,
        joined,
        integrated: integrated.changed_refs,
        pushed_to: push,
        pushed,
    })
}
