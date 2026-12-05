use std::{
    collections::BTreeMap,
    fmt::{self, Display, Formatter},
};

use trail_id::EntityId;
use trail_rules::Violation;

use crate::{Error, Label};

/// A current workflow violation, with the display keys of the tasks involved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleConflict {
    OpenSubtask { parent: Label, subtask: Label },
}

impl RuleConflict {
    pub fn participants(&self) -> impl Iterator<Item = EntityId> + '_ {
        let Self::OpenSubtask { parent, subtask } = self;
        [parent.id, subtask.id].into_iter()
    }
}

impl Display for RuleConflict {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::OpenSubtask { parent, subtask } => write!(
                f,
                "Task `{}` is complete while subtask `{}` is open.",
                parent.full(),
                subtask.full(),
            ),
        }
    }
}

pub(crate) fn labeled(
    violations: Vec<Violation>,
    keys: &BTreeMap<EntityId, String>,
) -> Result<BTreeMap<EntityId, Vec<RuleConflict>>, Error> {
    let label = |id| -> Result<Label, Error> {
        let key = keys.get(&id).ok_or(Error::Unnamed(id))?;
        Ok(Label {
            id,
            name: Some(key.clone()),
        })
    };
    let mut labeled = violations
        .into_iter()
        .map(|violation| {
            Ok(match violation {
                Violation::OpenSubtask { parent, subtask } => RuleConflict::OpenSubtask {
                    parent: label(parent)?,
                    subtask: label(subtask)?,
                },
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    labeled.sort_by(|a, b| {
        let RuleConflict::OpenSubtask {
            parent: ap,
            subtask: ac,
        } = a;
        let RuleConflict::OpenSubtask {
            parent: bp,
            subtask: bc,
        } = b;
        (&ap.name, &ac.name).cmp(&(&bp.name, &bc.name))
    });
    let mut by_task = BTreeMap::<_, Vec<_>>::new();
    for conflict in labeled {
        for id in conflict.participants() {
            by_task.entry(id).or_default().push(conflict.clone());
        }
    }
    Ok(by_task)
}
