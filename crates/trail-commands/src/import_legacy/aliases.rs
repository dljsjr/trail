use std::collections::{BTreeMap, BTreeSet};

use trail_legacy::{LegacyKey, Snapshot};

use super::ImportError;

pub(super) struct Aliases<'source> {
    targets: BTreeMap<&'source LegacyKey, &'source LegacyKey>,
    by_task: BTreeMap<&'source LegacyKey, Vec<&'source LegacyKey>>,
}

impl<'source> Aliases<'source> {
    pub(super) fn resolve(source: &'source Snapshot) -> Result<Self, ImportError> {
        let tasks: BTreeSet<_> = source.tasks().iter().map(|task| &task.key).collect();
        let moves: BTreeMap<_, _> = source
            .moves()
            .iter()
            .map(|record| (&record.old, record))
            .collect();
        let mut targets = BTreeMap::new();
        for origin in source.moves() {
            let mut chain = BTreeSet::new();
            let mut at = &origin.old;
            let terminal = loop {
                if let Some(&target) = tasks.get(at).or_else(|| targets.get(at)) {
                    break target;
                }
                let step = moves
                    .get(at)
                    .ok_or_else(|| ImportError::MissingMoveTarget {
                        origin: origin.old.as_str().to_owned(),
                        target: at.as_str().to_owned(),
                        path: origin.path.clone(),
                    })?;
                if !chain.insert(at) {
                    return Err(ImportError::MoveCycle {
                        origin: origin.old.as_str().to_owned(),
                        at: at.as_str().to_owned(),
                        path: origin.path.clone(),
                    });
                }
                at = &step.target;
            };
            targets.extend(chain.into_iter().map(|alias| (alias, terminal)));
        }
        let mut by_task: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (&alias, &task) in &targets {
            by_task.entry(task).or_default().push(alias);
        }
        Ok(Self { targets, by_task })
    }

    pub(super) fn target<'a>(&'a self, key: &'a LegacyKey) -> &'a LegacyKey {
        self.targets.get(key).copied().unwrap_or(key)
    }

    pub(super) fn keys_for<'a>(&'a self, primary: &'a LegacyKey) -> Vec<&'a str> {
        let mut keys: Vec<_> = std::iter::once(primary)
            .chain(self.by_task.get(primary).into_iter().flatten().copied())
            .map(LegacyKey::as_str)
            .collect();
        keys.sort_unstable();
        keys
    }
}
