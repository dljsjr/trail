use std::collections::BTreeMap;

use trail_jcs::Value;
use trail_payload::FieldName;
use trail_task::{Changes, Edit, Error};
use trail_vocab::Vocabulary;

fn fields(values: &[(&str, &str)]) -> BTreeMap<FieldName, Value> {
    values
        .iter()
        .map(|(field, value)| (field.parse().unwrap(), Value::String((*value).into())))
        .collect()
}

#[test]
fn complete_sets_status_and_resolution_together() {
    let vocabulary = Vocabulary::format_1();
    let current = fields(&[("status", "NOT STARTED")]);
    let resolution = vocabulary.parse_task_resolution("wontfix").unwrap();
    let patch = Edit::Complete(resolution)
        .plan(&vocabulary, &current)
        .unwrap();

    assert_eq!(
        patch.fields.into_iter().collect::<BTreeMap<_, _>>(),
        fields(&[("status", "COMPLETE"), ("resolution", "WONTFIX")])
    );
}

#[test]
fn pickup_assigns_the_clone_identity_and_uses_an_open_status() {
    let vocabulary = Vocabulary::format_1();
    let current = fields(&[("status", "NOT STARTED")]);
    let author = format!("{:0<52}", "a12").parse().unwrap();
    let patch = Edit::Pickup(author).plan(&vocabulary, &current).unwrap();

    assert_eq!(
        patch.fields.into_iter().collect::<BTreeMap<_, _>>(),
        fields(&[("status", "IN PROGRESS"), ("assignee", &author.to_string())])
    );
}

#[test]
fn reopening_or_changing_to_an_open_status_clears_resolution() {
    let vocabulary = Vocabulary::format_1();
    let current = fields(&[("status", "COMPLETE"), ("resolution", "DONE")]);
    for (edit, status) in [
        (Edit::Reopen, "IN PROGRESS"),
        (
            Edit::Update(Changes {
                status: Some(vocabulary.parse_task_status("NEEDS REVIEW").unwrap()),
                ..Changes::default()
            }),
            "NEEDS REVIEW",
        ),
    ] {
        let patch = edit.plan(&vocabulary, &current).unwrap();
        let mut expected = fields(&[("status", status)]);
        expected.insert("resolution".parse().unwrap(), Value::Null);
        assert_eq!(
            patch.fields.into_iter().collect::<BTreeMap<_, _>>(),
            expected
        );
    }
}

#[test]
fn close_by_update_keeps_a_valid_stored_resolution() {
    let vocabulary = Vocabulary::format_1();
    let current = fields(&[("status", "COMPLETE"), ("resolution", "DONE")]);
    let edit = Edit::Update(Changes {
        status: Some(vocabulary.parse_task_status("COMPLETE").unwrap()),
        ..Changes::default()
    });

    let patch = edit.plan(&vocabulary, &current).unwrap();
    assert_eq!(
        patch.fields.into_iter().collect::<BTreeMap<_, _>>(),
        fields(&[("status", "COMPLETE")])
    );
}

#[test]
fn close_by_update_refuses_an_unknown_stored_resolution() {
    let vocabulary = Vocabulary::format_1();
    let current = fields(&[("status", "COMPLETE"), ("resolution", "CANCELLED")]);
    let edit = Edit::Update(Changes {
        status: Some(vocabulary.parse_task_status("COMPLETE").unwrap()),
        ..Changes::default()
    });

    assert_eq!(
        edit.plan(&vocabulary, &current),
        Err(Error::ResolutionRequired)
    );
}

#[test]
fn an_ordinary_update_cannot_close_without_a_resolution() {
    let vocabulary = Vocabulary::format_1();
    let current = fields(&[("status", "NOT STARTED")]);
    let edit = Edit::Update(Changes {
        status: Some(vocabulary.parse_task_status("COMPLETE").unwrap()),
        ..Changes::default()
    });
    assert_eq!(
        edit.plan(&vocabulary, &current),
        Err(Error::ResolutionRequired)
    );
}
