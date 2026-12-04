mod format;
mod history;
mod projects;
mod tasks;

use std::collections::BTreeMap;

use trail_commands::{Label, ProjectView, TaskView};
use trail_id::EntityId;
use trail_jcs::Value;
use trail_payload::FieldName;

pub const TASK_ID: &str = "0123456789abcdefghjkmnpqrstvwxyz0123456789abcdefghjg";
pub const USER_ID: &str = "zyxwvtsrqpnmkjhgfedcba9876543210zyxwvtsrqpnmkjhgfed0";

pub fn id(text: &str) -> EntityId {
    text.parse().unwrap()
}

fn fields(pairs: &[(&str, &str)]) -> BTreeMap<FieldName, Value> {
    pairs
        .iter()
        .map(|(name, value)| (name.parse().unwrap(), Value::String((*value).into())))
        .collect()
}

pub fn task() -> TaskView {
    TaskView {
        id: id(TASK_ID),
        key: "APP-abcd".into(),
        project: Some(Label {
            id: id(USER_ID),
            name: Some("APP".into()),
        }),
        kind: Some("TASK".into()),
        parent: None,
        assignee: Some(Label {
            id: id(USER_ID),
            name: Some("Test User".into()),
        }),
        reporter: Some(Label {
            id: id(USER_ID),
            name: None,
        }),
        fields: fields(&[
            ("title", "First task"),
            ("status", "IN PROGRESS"),
            ("priority", "LOW"),
        ]),
        body: "Body text\nsecond line\n".into(),
        relations: vec![],
        conflicts: vec![],
        created_at: Some(1_796_000_000_123_u64.try_into().unwrap()),
        updated_at: Some(1_796_000_060_000_u64.try_into().unwrap()),
    }
}

pub fn project() -> ProjectView {
    ProjectView {
        id: id(USER_ID),
        key: Some("APP".parse().unwrap()),
        fields: fields(&[
            ("key", "APP"),
            ("name", "App"),
            ("description", "Test project"),
            ("when_to_read", "Tests"),
        ]),
        body: String::new(),
        conflicts: vec![],
        created_at: Some(1_796_000_000_123_u64.try_into().unwrap()),
        updated_at: Some(1_796_000_000_123_u64.try_into().unwrap()),
    }
}
