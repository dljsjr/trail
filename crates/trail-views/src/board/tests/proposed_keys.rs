use std::{collections::BTreeMap, sync::OnceLock};

use hegel::{TestCase, generators as gs};
use trail_id::EntityId;
use trail_op::{OrderedRecords, Record};
use trail_testkit::{KeyRow, append_records, whole_board_key};

use super::*;

#[hegel::test(test_cases = 48)]
fn proposed_keys_agree_with_the_whole_board(tc: TestCase) {
    let replace = tc.draw(gs::booleans());
    let relocate = tc.draw(gs::booleans());
    let before = tc.draw(gs::integers::<usize>().max_value(2));
    let after = tc.draw(gs::integers::<usize>().max_value(2));

    let schema = Schema::format_1();
    let [first_project, second_project, other_project, first, second] = collision_fixture(&schema);
    let first_id = first.entity();
    let second_id = second.entity();
    let mut records = vec![first_project.clone(), second_project.clone(), first.clone()];
    let first_text = first_id.to_string();
    let shared = first_text
        .bytes()
        .zip(second_id.to_string().bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let shortest = if relocate { 4 } else { shared + 1 };
    let claim =
        |extra| (extra != 0).then(|| format!("APP-{}", &first_text[..shortest + extra - 1]));
    if replace {
        records.push(second.clone());
        if let Some(key) = claim(before) {
            records.push(legacy_claim(second_id, &key));
        }
    }
    records.push(other_project.clone());
    let repo = GixFixture::new();
    let store = store(&repo);
    append_records(|| repo.open(), &records);

    let mut proposed = trail_entity::task(
        &schema,
        second_id,
        OrderedRecords::new([second.clone()]).unwrap(),
    )
    .unwrap()
    .entity;
    proposed.legacy_keys = claim(after).map(|key| vec![key]);
    let proposed_project = if relocate {
        proposed.parent = other_project.entity();
        "OTHER"
    } else {
        "APP"
    };
    let board_with_proposal = [
        KeyRow {
            id: first_id,
            project_key: Some("APP"),
            legacy_keys: &[],
        },
        KeyRow {
            id: second_id,
            project_key: Some(proposed_project),
            legacy_keys: proposed.legacy_keys.as_deref().unwrap_or_default(),
        },
    ];

    PinnedBoard::read(&store, &schema, no_wait, no_warning, |board| {
        for (row, project) in board_with_proposal
            .into_iter()
            .zip([first_project.entity(), proposed.parent])
        {
            let parents = [(proposed.id, proposed.parent)].into();
            let key = board
                .key_including(row.id, Some(project), &parents, Some(&proposed))?
                .unwrap();
            assert_eq!(key, whole_board_key(row, &board_with_proposal));
        }
        Ok(())
    })
    .unwrap();
}

pub(super) fn collision_fixture(schema: &Schema) -> &'static [Record; 5] {
    static RECORDS: OnceLock<[Record; 5]> = OnceLock::new();
    RECORDS.get_or_init(|| {
        let first = project("APP", "First");
        let second = project("APP", "Second");
        let mut prefixes = BTreeMap::new();
        // Real IDs are hashes. Uniform IDs rarely share four symbols on this board.
        let (a, b) = (0..8192)
            .find_map(|salt| {
                let projects = [first.entity(), second.entity()];
                let side = salt % 2;
                let record =
                    task_record(schema, projects[side], None, &format!("Task {salt}"), None);
                let prefix = record.entity().to_string()[..4].to_owned();
                if let Some(peer) = prefixes.remove(&(prefix.clone(), 1 - side)) {
                    return Some(if side == 0 {
                        (record, peer)
                    } else {
                        (peer, record)
                    });
                }
                prefixes.insert((prefix, side), record);
                None
            })
            .unwrap();
        [first, second, project("OTHER", "Other"), a, b]
    })
}

fn project(key: &str, name: &str) -> Record {
    Record::parse(format!(r#"{{"author":"0000000000000000000000000000000000000000000000000000","lamport":1,"nonce":"00000000000000000000000000","op":"create","payload":{{"fields":{{"key":"{key}","name":"{name}"}}}},"source":"command","ts":1,"type":"project","v":1}}"#).as_bytes()).unwrap()
}

fn legacy_claim(id: EntityId, key: &str) -> Record {
    Record::parse(format!(r#"{{"author":"0000000000000000000000000000000000000000000000000000","entity":"{id}","lamport":2,"nonce":"00000000000000000000000000","op":"set_field","payload":{{"field":"legacy_keys","value":["{key}"]}},"source":"command","ts":2,"type":"task","v":1}}"#).as_bytes()).unwrap()
}
