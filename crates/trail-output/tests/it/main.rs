// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::unwrap_used)]

mod format;
mod history;
mod projects;
mod tasks;

use trail_id::EntityId;
use trail_schema::Schema;
use trail_views::{Label, ProjectView, TaskSummary, TaskView};

pub const TASK_ID: &str = "0123456789abcdefghjkmnpqrstvwxyz0123456789abcdefghjg";
pub const USER_ID: &str = "zyxwvtsrqpnmkjhgfedcba9876543210zyxwvtsrqpnmkjhgfed0";

pub fn id(text: &str) -> EntityId {
    text.parse().unwrap()
}

pub fn task() -> TaskSummary {
    let schema = Schema::format_1();
    TaskSummary {
        id: id(TASK_ID),
        key: "APP-abcd".into(),
        project: Some(Label {
            id: id(USER_ID),
            name: Some("APP".into()),
        }),
        divergent: None,
        kind: schema.parse_task_kind("task").unwrap(),
        parent: None,
        title: "First task".parse().unwrap(),
        status: schema.parse_task_status("in progress").unwrap(),
        priority: schema.parse_task_priority("low").unwrap(),
        resolution: None,
        assignee: Label {
            id: id(USER_ID),
            name: Some("Test User".into()),
        },
        reporter: Label {
            id: id(USER_ID),
            name: None,
        },
        body: "Body text\nsecond line\n".into(),
        relations: Default::default(),
        created_at: 1_796_000_000_123_u64.try_into().unwrap(),
        updated_at: 1_796_000_060_000_u64.try_into().unwrap(),
    }
}

pub fn task_view() -> TaskView {
    TaskView {
        summary: task(),
        legacy_keys: None,
        conflicts: vec![],
        rule_conflicts: vec![],
    }
}

pub fn project() -> ProjectView {
    ProjectView {
        id: id(USER_ID),
        key: "APP".parse().unwrap(),
        name: "App".parse().unwrap(),
        description: Some("Test project".parse().unwrap()),
        when_to_read: Some("Tests".parse().unwrap()),
        status: None,
        body: String::new(),
        created_at: 1_796_000_000_123_u64.try_into().unwrap(),
        updated_at: 1_796_000_000_123_u64.try_into().unwrap(),
    }
}
