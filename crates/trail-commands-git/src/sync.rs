use std::{
    collections::{BTreeMap, btree_map::Entry},
    fmt::Display,
    rc::Rc,
    sync::Arc,
};

use trail_commands::{Diagnostics, Session, SyncReport};
use trail_git_config::{GitConfig, SyncRemotes};
use trail_integration::{CheckedReads, SyncSource};
use trail_layout::RemoteName;
use trail_repository::Checked;
use trail_schema::Schema;
use trail_store::LogReads;
use trail_transport::PushStatus;

use crate::{Error, Git, GitClone, index_dir, read_settings, recorder};

/// Brings in the changes of `from`, or of every remote in `trail.fetch`
/// without one, and with `publish` shares the result with `trail.push`.
pub fn sync(
    checked: Checked,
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
    let fetch = || std::iter::once(&first).chain(&others);
    let push = publish.then_some(push);
    // The remote to push to is fetched even if its changes aren't brought in:
    // its data must be compared before anything is pushed to it.
    let compared = push
        .iter()
        .filter(|push| !fetch().any(|name| name == *push));
    let remotes = fetch()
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
    let selected = Sources::observe(&first, &others, push.as_ref(), source)?;
    let joining = selected.joining();
    let progress = |message: &dyn Display| diagnostics.progress(message);
    let report = {
        let diagnostics = Rc::clone(&diagnostics);
        move |error: &trail_opindex::SaveError| diagnostics.warn(error)
    };
    let directory = index_dir(&checked);
    let mut reads = LogReads::default();
    let (store, joined) = trail_integration::open_or_join(
        backend,
        joining,
        CheckedReads {
            schema: &schema,
            histories: &mut reads,
        },
        directory.clone(),
        report,
        progress,
    )
    .map_err(trail_commands::Error::from)?;
    let observer = recorder(&checked, &diagnostics);
    let clone = GitClone {
        checked,
        config: Rc::clone(&config),
        durability: settings.durability,
    };
    let mut session = Session::open(store, clone, diagnostics, schema).observing(observer);
    let integrated = session.integrate(
        selected.iter(),
        selected.destination.as_ref(),
        directory,
        joined,
        reads,
    )?;
    let mut pushed = 0;
    if let Some(permit) = integrated.push {
        let remote = permit.remote().clone();
        let report = trail_transport::push(&config, permit)?;
        match report.status {
            PushStatus::Updated => pushed = 1,
            PushStatus::UpToDate => {}
            PushStatus::Refused {
                kind,
                reason,
                destination,
            } => {
                return Err(Error::PushRejected {
                    remote,
                    kind,
                    reason,
                    destination,
                    stderr: report.stderr,
                });
            }
        }
    }
    Ok(SyncReport {
        first_fetched: first,
        also_fetched: others,
        joined,
        integrated: usize::from(joined) + integrated.changed_refs,
        pushed_to: push,
        pushed,
    })
}

struct Sources {
    first: SyncSource,
    others: Vec<SyncSource>,
    destination: Option<SyncSource>,
}

impl Sources {
    fn observe(
        first: &RemoteName,
        others: &[RemoteName],
        push: Option<&RemoteName>,
        mut read: impl FnMut(&RemoteName) -> Result<SyncSource, Error>,
    ) -> Result<Self, Error> {
        let mut tracking_by_name = BTreeMap::new();
        let mut select = |name: &RemoteName| -> Result<SyncSource, Error> {
            let tracking = match tracking_by_name.entry(name.clone()) {
                Entry::Occupied(entry) => *entry.get(),
                Entry::Vacant(entry) => *entry.insert(read(name)?.tracking),
            };
            Ok(SyncSource {
                remote: name.clone(),
                tracking,
            })
        };
        let first = select(first)?;
        let others = others.iter().map(&mut select).collect::<Result<_, _>>()?;
        let destination = push.map(select).transpose()?;
        Ok(Self {
            first,
            others,
            destination,
        })
    }

    fn iter(&self) -> impl Clone + Iterator<Item = &SyncSource> {
        std::iter::once(&self.first).chain(&self.others)
    }

    fn joining(&self) -> &SyncSource {
        self.iter()
            .find(|source| source.tracking.is_some())
            .unwrap_or(&self.first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_sources_and_the_push_destination_share_the_first_observation() {
        let origin: RemoteName = "origin".parse().unwrap();
        let fork: RemoteName = "fork".parse().unwrap();
        let tip = "1111111111111111111111111111111111111111".parse().unwrap();
        let mut observations = Vec::new();
        let sources = Sources::observe(
            &origin,
            &[fork.clone(), origin.clone()],
            Some(&origin),
            |name| {
                observations.push(name.clone());
                Ok(SyncSource {
                    remote: name.clone(),
                    tracking: (name == &origin).then_some(tip),
                })
            },
        )
        .unwrap();

        assert_eq!(observations, [origin.clone(), fork.clone()]);
        assert_eq!(
            sources
                .iter()
                .map(|source| &source.remote)
                .collect::<Vec<_>>(),
            [&origin, &fork, &origin]
        );
        assert_eq!(sources.destination.unwrap().tracking, Some(tip));
    }

    #[test]
    fn no_data_from_sources_keeps_the_first_source_even_if_the_destination_has_data() {
        let origin: RemoteName = "origin".parse().unwrap();
        let fork: RemoteName = "fork".parse().unwrap();
        let push: RemoteName = "push".parse().unwrap();
        let tip = "1111111111111111111111111111111111111111".parse().unwrap();
        let mut observations = Vec::new();
        let sources = Sources::observe(&origin, std::slice::from_ref(&fork), Some(&push), |name| {
            observations.push(name.clone());
            Ok(SyncSource {
                remote: name.clone(),
                tracking: (name == &push).then_some(tip),
            })
        })
        .unwrap();

        assert_eq!(sources.joining().remote, origin);
        assert_eq!(sources.joining().tracking, None);
        assert_eq!(sources.destination.unwrap().tracking, Some(tip));
        assert_eq!(observations, [origin, fork, push]);
    }
}
