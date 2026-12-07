use std::{fmt::Display, rc::Rc, sync::Arc};

use trail_commands::{Diagnostics, Session, SyncReport, TaskFiles};
use trail_git_config::{GitConfig, SyncRemotes};
use trail_integration::SyncSource;
use trail_layout::RemoteName;
use trail_repository::Checked;
use trail_schema::Schema;
use trail_transport::PushStatus;

use crate::{Error, Git, GitClone, index_path, read_settings, recorder};

/// Brings in the changes of `from`, or of every remote in `trail.fetch`
/// without one, and with `publish` shares the result with `trail.push`.
pub fn sync<R: TaskFiles>(
    checked: Checked,
    task_files: R,
    from: Option<RemoteName>,
    publish: bool,
    diagnostics: Rc<dyn Diagnostics>,
    schema: Arc<Schema>,
) -> Result<SyncReport, Error> {
    let config = Rc::new(GitConfig::open(&checked)?);
    let settings = read_settings(&config, diagnostics.as_ref())?;
    let SyncRemotes {
        fetch,
        also_fetch,
        push,
    } = config.sync_remotes()?;
    let (first, others) = match from {
        Some(remote) => (remote, Vec::new()),
        None => (fetch, also_fetch),
    };
    let fetch: Vec<_> = std::iter::once(first.clone()).chain(others).collect();
    let push = publish.then_some(push);
    // The remote to push to is fetched even if its changes aren't brought in:
    // its data must be compared before anything is pushed to it.
    let compared = push.iter().filter(|push| !fetch.contains(push));
    let remotes = fetch
        .iter()
        .chain(compared)
        .map(|name| config.remote(name))
        .collect::<Result<Vec<_>, _>>()?;
    for remote in &remotes {
        trail_transport::fetch(remote, settings.durability)?;
    }
    let backend = Git::open(&checked, settings.durability)?;
    let source = |name: &RemoteName| -> Result<SyncSource, Error> {
        Ok(SyncSource {
            remote: name.clone(),
            tracking: backend.tracking_tip(name)?,
        })
    };
    let sources = fetch.iter().map(source).collect::<Result<Vec<_>, _>>()?;
    let destination = push.as_ref().map(source).transpose()?;
    // A repository without Trail data joins the first remote that has some.
    let fallback = SyncSource {
        remote: first,
        tracking: None,
    };
    let joining = sources
        .iter()
        .find(|source| source.tracking.is_some())
        .unwrap_or(&fallback);
    let progress = |message: &dyn Display| diagnostics.progress(message);
    let report = {
        let diagnostics = Rc::clone(&diagnostics);
        move |error: &trail_opindex::SaveError| diagnostics.warn(error)
    };
    let index = index_path(&checked);
    let (store, joined) =
        trail_integration::open_or_join(backend, joining, &schema, index.clone(), report, progress)
            .map_err(trail_commands::Error::from)?;
    let observer = recorder(&checked, &diagnostics);
    let clone = GitClone {
        checked,
        config: Rc::clone(&config),
        durability: settings.durability,
    };
    let mut session =
        Session::open(store, clone, task_files, diagnostics, schema).observing(observer);
    let integrated = session.integrate(&sources, destination.as_ref(), index, joined)?;
    let mut pushed = 0;
    if let Some(permit) = integrated.push {
        let remote = permit.remote().clone();
        let report = trail_transport::push(&config, permit)?;
        if matches!(report.status, PushStatus::Refused { .. }) {
            return Err(Error::PushRejected { remote, report });
        }
        pushed = usize::from(report.status == PushStatus::Updated);
    }
    Ok(SyncReport {
        fetched: fetch,
        joined,
        integrated: usize::from(joined) + integrated.changed_refs,
        pushed_to: push,
        pushed,
    })
}
