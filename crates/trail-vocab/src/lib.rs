//! The board's vocabulary for writes and rule checks (storage spec 5.5).

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("{value:?} is not a valid {vocabulary}. Use one of: {accepted}.")]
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

const INITIAL_STATUS: &str = "NOT STARTED";
const IN_PROGRESS_STATUS: &str = "IN PROGRESS";
const CLOSED_STATUS: &str = "COMPLETE";
const TASK_KIND: &str = "TASK";
const SUBTASK_KIND: &str = "SUBTASK";
const DEFAULT_PRIORITY: &str = "MEDIUM";

impl Vocabulary {
    pub fn initial_status(&self) -> TaskStatus {
        self.parse_task_status(INITIAL_STATUS)
            .expect("built-in initial status")
    }

    pub fn in_progress_status(&self) -> TaskStatus {
        self.parse_task_status(IN_PROGRESS_STATUS)
            .expect("built-in active status")
    }

    pub fn closed_status(&self) -> TaskStatus {
        self.parse_task_status(CLOSED_STATUS)
            .expect("built-in closed status")
    }

    pub fn default_task_kind(&self, has_parent: bool) -> TaskKind {
        self.parse_task_kind(if has_parent { SUBTASK_KIND } else { TASK_KIND })
            .expect("built-in task kind")
    }

    pub fn is_subtask(&self, kind: &TaskKind) -> bool {
        kind.as_str() == SUBTASK_KIND
    }

    pub fn is_parent_kind(&self, stored_kind: &str) -> bool {
        self.task_kinds
            .iter()
            .any(|kind| kind.as_str() == stored_kind && !self.is_subtask(kind))
    }

    pub fn is_task_resolution(&self, stored_resolution: &str) -> bool {
        self.task_resolutions
            .iter()
            .any(|word| word.as_str() == stored_resolution)
    }

    pub fn default_task_priority(&self) -> TaskPriority {
        self.parse_task_priority(DEFAULT_PRIORITY)
            .expect("built-in task priority")
    }

    /// Tests the stored word without normalizing it as command input.
    pub fn is_closed(&self, stored_status: Option<&str>) -> bool {
        self.closed_task_statuses
            .iter()
            .any(|closed| Some(closed.as_str()) == stored_status)
    }

    pub fn format_1() -> Self {
        Self {
            task_statuses: words(
                [
                    INITIAL_STATUS,
                    IN_PROGRESS_STATUS,
                    "NEEDS REVIEW",
                    CLOSED_STATUS,
                ],
                TaskStatus,
            ),
            closed_task_statuses: words([CLOSED_STATUS], TaskStatus),
            task_kinds: words([TASK_KIND, "BUG", SUBTASK_KIND], TaskKind),
            task_priorities: words(["LOW", DEFAULT_PRIORITY, "HIGH"], TaskPriority),
            task_resolutions: words(["DONE", "WONTFIX"], TaskResolution),
            project_statuses: words(["active", "paused", "archived"], ProjectStatus),
            relation_types: words(["blocked_by", "depends_on", "related"], RelationType),
        }
    }
}
