//! The board's vocabulary for writes and rule checks (storage spec 5.5).

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("unknown {vocabulary} {value:?}. Use one of: {accepted}")]
pub struct UnknownValue {
    vocabulary: &'static str,
    value: String,
    accepted: String,
}

macro_rules! vocabulary {
    ($($value:ident, $parse:ident, $values:ident, $name:literal;)*) => {
        #[derive(Debug)]
        pub struct Vocabulary {
            $($values: Vec<$value>,)*
            closed_task_statuses: Vec<TaskStatus>,
        }

        impl Vocabulary {
            $(pub fn $parse(&self, input: &str) -> Result<$value, UnknownValue> {
                let spelling = normalize(input);
                self.$values.iter()
                    .find(|value| normalize(value.as_str()) == spelling)
                    .cloned()
                    .ok_or_else(|| UnknownValue {
                        vocabulary: $name,
                        value: input.to_owned(),
                        accepted: self.$values.iter().map($value::as_str).collect::<Vec<_>>().join(", "),
                    })
            })*
        }

        $(
            #[derive(Clone, Debug, PartialEq, Eq)]
            pub struct $value(String);

            impl $value {
                pub fn as_str(&self) -> &str {
                    &self.0
                }
            }
        )*
    }
}

vocabulary! {
    TaskStatus, parse_task_status, task_statuses, "task status";
    TaskKind, parse_task_kind, task_kinds, "task kind";
    TaskPriority, parse_task_priority, task_priorities, "task priority";
    TaskResolution, parse_task_resolution, task_resolutions, "task resolution";
    ProjectStatus, parse_project_status, project_statuses, "project status";
    RelationType, parse_relation_type, relation_types, "relation type";
}

fn normalize(word: &str) -> String {
    word.to_uppercase().replace('_', " ")
}

fn words<T, const N: usize>(values: [&str; N], wrap: impl Fn(String) -> T) -> Vec<T> {
    values
        .into_iter()
        .map(|word| wrap(word.to_owned()))
        .collect()
}

impl Vocabulary {
    /// Tests the stored word without normalizing it as command input.
    pub fn is_closed(&self, stored_status: Option<&str>) -> bool {
        self.closed_task_statuses
            .iter()
            .any(|closed| Some(closed.as_str()) == stored_status)
    }

    pub fn format_1() -> Self {
        const CLOSED: &str = "COMPLETE";
        Self {
            task_statuses: words(
                ["NOT STARTED", "IN PROGRESS", "NEEDS REVIEW", CLOSED],
                TaskStatus,
            ),
            closed_task_statuses: words([CLOSED], TaskStatus),
            task_kinds: words(["TASK", "BUG", "SUBTASK"], TaskKind),
            task_priorities: words(["LOW", "MEDIUM", "HIGH"], TaskPriority),
            task_resolutions: words(["DONE", "WONTFIX"], TaskResolution),
            project_statuses: words(["active", "paused", "archived"], ProjectStatus),
            relation_types: words(["blocked_by", "depends_on", "related"], RelationType),
        }
    }
}
