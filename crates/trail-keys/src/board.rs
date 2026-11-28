use trail_id::EntityId;

use crate::ProjectKey;

pub struct TaskKeyEntry<'a> {
    pub id: EntityId,
    pub project_key: Option<&'a ProjectKey>,
    pub legacy_key: Option<&'a str>,
}

pub struct BoardKeys<'a> {
    tasks: &'a [TaskKeyEntry<'a>],
    min_key_length: usize,
}

impl<'a> BoardKeys<'a> {
    /// Takes the minimum key length from the already parsed store config.
    pub fn new(tasks: &'a [TaskKeyEntry<'a>], min_key_length: usize) -> Self {
        Self {
            tasks,
            min_key_length,
        }
    }

    pub fn display_key(&self, id: EntityId) -> Option<String> {
        let task = self.tasks.iter().find(|task| task.id == id)?;
        let encoded = id.to_string();
        let Some(project) = task.project_key else {
            return Some(encoded);
        };
        let shortest = self
            .tasks
            .iter()
            .filter(|other| other.id != id && other.project_key == Some(project))
            .map(|other| 1 + shared_prefix(&encoded, &other.id.to_string()))
            .fold(self.min_key_length, usize::max);
        let key = (shortest..encoded.len())
            .map(|length| format!("{project}-{}", &encoded[..length]))
            .find(|key| {
                !self
                    .tasks
                    .iter()
                    .any(|other| other.id != id && other.legacy_key == Some(key.as_str()))
            })
            .unwrap_or_else(|| format!("{project}-{encoded}"));
        Some(key)
    }
}

fn shared_prefix(left: &str, right: &str) -> usize {
    left.bytes()
        .zip(right.bytes())
        .take_while(|(a, b)| a == b)
        .count()
}
