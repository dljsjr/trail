//! Schema for reads, writes and rule checks.

pub mod fields;
mod history;

use trail_id::EntityId;
use trail_payload::{RelationType, relation_type};

pub use fields::TaskData;
pub use history::{FieldError, History, LogError, TypedLog};

/// The reserved identity that an assignee names when nobody owns a task. No
/// history holds it.
pub const UNASSIGNED: EntityId = EntityId::from_bytes([
    0xd1, 0x0e, 0xaf, 0x36, 0x67, 0xd3, 0x4d, 0x9a, 0x09, 0x8e, 0x96, 0xea, 0x2f, 0xdc, 0x92, 0xdc,
    0xdc, 0x7d, 0xeb, 0x6e, 0x56, 0xd4, 0x6a, 0xd7, 0xbd, 0x1c, 0x23, 0xb8, 0xdc, 0x0e, 0x0b, 0xd0,
]);
pub const UNASSIGNED_NAME: &str = "UNASSIGNED";

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("must be {accepted}")]
pub struct UnknownValue {
    accepted: String,
}

macro_rules! schema {
    ($($value:ident, $parse:ident, $stored:ident, $values:ident: $len:literal;)*) => {
        #[derive(Debug)]
        pub struct Schema {
            $($values: [$value; $len],)*
            relation_types: [RelationType; 3],
            initial_status: TaskStatus,
            pickup_status: TaskStatus,
            review_status: TaskStatus,
            closed_statuses: [TaskStatus; 1],
            done_resolution: TaskResolution,
            default_kind: TaskKind,
            subtask_kind: TaskKind,
            default_priority: TaskPriority,
        }

        impl Schema {
            $(pub fn $parse(&self, input: &str) -> Result<$value, UnknownValue> {
                let [first, middle @ .., last] = &self.$values;
                parse_word(input, first, middle, last, $value::as_str)
            }

            pub fn $stored(&self, word: &str) -> Option<&$value> {
                self.$values.iter().find(|value| value.as_str() == word)
            }

            pub fn $values(&self) -> &[$value] {
                &self.$values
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

schema! {
    TaskStatus, parse_task_status, stored_task_status, task_statuses: 4;
    TaskKind, parse_task_kind, interface_task_kind, task_kinds: 3;
    TaskPriority, parse_task_priority, stored_task_priority, task_priorities: 3;
    TaskResolution, parse_task_resolution, stored_task_resolution, task_resolutions: 2;
    ProjectStatus, parse_project_status, stored_project_status, project_statuses: 3;
}

fn parse_word<T: Clone>(
    input: &str,
    first: &T,
    middle: &[T],
    last: &T,
    as_str: fn(&T) -> &str,
) -> Result<T, UnknownValue> {
    let spelling = input.to_uppercase().replace('_', " ");
    let leading = std::iter::once(first).chain(middle);
    leading
        .clone()
        .chain([last])
        .find(|word| normalized(as_str(word)).eq(spelling.bytes()))
        .cloned()
        .ok_or_else(|| {
            let last = as_str(last);
            let accepted = if middle.is_empty() {
                format!("{} or {last}", as_str(first))
            } else {
                let leading: Vec<_> = leading.map(as_str).collect();
                format!("{}, or {last}", leading.join(", "))
            };
            UnknownValue { accepted }
        })
}

fn normalized(word: &str) -> impl Iterator<Item = u8> + '_ {
    word.bytes().map(|byte| match byte {
        b'_' => b' ',
        other => other.to_ascii_uppercase(),
    })
}

impl Schema {
    pub fn parse_relation_type(&self, input: &str) -> Result<RelationType, UnknownValue> {
        let [first, middle @ .., last] = &self.relation_types;
        parse_word(input, first, middle, last, RelationType::as_str)
    }

    pub fn relation_types(&self) -> &[RelationType] {
        &self.relation_types
    }

    pub fn blocker_relation(&self) -> &RelationType {
        let [blocked_by, ..] = &self.relation_types;
        blocked_by
    }

    pub fn dependency_relation(&self) -> &RelationType {
        let [_, depends_on, _] = &self.relation_types;
        depends_on
    }

    pub fn related_relation(&self) -> &RelationType {
        let [.., related] = &self.relation_types;
        related
    }

    pub fn initial_status(&self) -> &TaskStatus {
        &self.initial_status
    }

    pub fn pickup_status(&self) -> &TaskStatus {
        &self.pickup_status
    }

    pub fn closed_status(&self) -> &TaskStatus {
        let [status] = &self.closed_statuses;
        status
    }

    pub fn default_task_kind(&self, has_parent: bool) -> &TaskKind {
        if has_parent {
            &self.subtask_kind
        } else {
            &self.default_kind
        }
    }

    pub fn is_subtask(&self, kind: &TaskKind) -> bool {
        kind == &self.subtask_kind
    }

    pub fn stored_task_kind(&self, name: &str) -> Option<&TaskKind> {
        self.interface_task_kind(name)
            .filter(|kind| !self.is_subtask(kind))
    }

    pub fn shown_task_kind<'a>(
        &'a self,
        stored: &'a TaskKind,
        has_task_parent: bool,
    ) -> &'a TaskKind {
        if has_task_parent {
            &self.subtask_kind
        } else {
            stored
        }
    }

    pub fn default_task_priority(&self) -> &TaskPriority {
        &self.default_priority
    }

    pub fn is_closed(&self, status: &TaskStatus) -> bool {
        self.closed_statuses.contains(status)
    }

    pub fn needs_resolved_blockers(
        &self,
        status: &TaskStatus,
        resolution: Option<&TaskResolution>,
    ) -> bool {
        status == &self.review_status
            || (self.is_closed(status) && resolution == Some(&self.done_resolution))
    }

    pub fn format_1() -> Self {
        let initial_status = TaskStatus("NOT STARTED".into());
        let pickup_status = TaskStatus("IN PROGRESS".into());
        let review_status = TaskStatus("NEEDS REVIEW".into());
        let closed_status = TaskStatus("COMPLETE".into());
        let done_resolution = TaskResolution("DONE".into());
        let default_kind = TaskKind("TASK".into());
        let subtask_kind = TaskKind("SUBTASK".into());
        let default_priority = TaskPriority("MEDIUM".into());
        Self {
            task_statuses: [
                initial_status.clone(),
                pickup_status.clone(),
                review_status.clone(),
                closed_status.clone(),
            ],
            task_kinds: [
                default_kind.clone(),
                TaskKind("BUG".into()),
                subtask_kind.clone(),
            ],
            task_priorities: [
                TaskPriority("LOW".into()),
                default_priority.clone(),
                TaskPriority("HIGH".into()),
            ],
            task_resolutions: [done_resolution.clone(), TaskResolution("WONTFIX".into())],
            project_statuses: ["active", "paused", "archived"]
                .map(|value| ProjectStatus(value.into())),
            relation_types: [
                relation_type!("blocked_by"),
                relation_type!("depends_on"),
                relation_type!("related"),
            ],
            initial_status,
            pickup_status,
            review_status,
            closed_statuses: [closed_status],
            done_resolution,
            default_kind,
            subtask_kind,
            default_priority,
        }
    }
}
