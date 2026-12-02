use trail_id::{EntityId, OpId};
use trail_layout::StoreRef;
use trail_op::{EntityType, OpKind};
use trail_store::Error;

fn id(digit: char) -> OpId {
    digit.to_string().repeat(52).parse().unwrap()
}

#[test]
fn each_error_says_what_is_wrong_with_the_setup() {
    let cases = [
        (
            Error::MissingConfig,
            "Trail isn't set up in this repository",
        ),
        (
            Error::AlreadyInitialized,
            "Trail is already set up in this repository",
        ),
        (
            Error::NewerConfig(2),
            "This repository's Trail data was written by a newer version of Trail (format 2)",
        ),
        (
            Error::TrackedStore {
                first: "origin".parse().unwrap(),
                rest: vec![],
            },
            "Trail isn't set up in this repository, but Git remote `origin` has Trail data",
        ),
        (
            Error::TrackedStore {
                first: "fork".parse().unwrap(),
                rest: vec!["origin".parse().unwrap()],
            },
            "Trail isn't set up in this repository, but Git remotes `fork` and `origin` have Trail data",
        ),
        (
            Error::TrackingRefName("refs/trail-remotes/@mirror/config".to_owned()),
            "Trail isn't set up in this repository, and Git ref `refs/trail-remotes/@mirror/config` isn't from a remote that Trail can sync with",
        ),
        (
            Error::OrphanedRefs {
                first: StoreRef::Entity(EntityType::Task),
                rest: vec![],
            },
            "Trail data is damaged: Git ref `refs/trail/config` is missing, but `refs/trail/tasks` exists",
        ),
        (
            Error::OrphanedRefs {
                first: StoreRef::Entity(EntityType::Task),
                rest: vec![StoreRef::Entity(EntityType::Project)],
            },
            "Trail data is damaged: Git ref `refs/trail/config` is missing, but `refs/trail/tasks` and `refs/trail/projects` exist",
        ),
        (
            Error::OrphanedRefs {
                first: StoreRef::Entity(EntityType::Task),
                rest: vec![
                    StoreRef::Entity(EntityType::Project),
                    StoreRef::Entity(EntityType::Identity),
                ],
            },
            "Trail data is damaged: Git ref `refs/trail/config` is missing, but `refs/trail/tasks`, `refs/trail/projects`, and `refs/trail/identities` exist",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn each_error_about_damaged_data_starts_with_that_fact() {
    let operation = id('0');
    let cases = [
        (
            Error::ConfigParents("abc".to_owned()),
            "Trail data is damaged: the settings commit abc has a parent".to_owned(),
        ),
        (
            Error::ConfigTree {
                commit: "abc".to_owned(),
            },
            "Trail data is damaged: settings commit abc holds files other than config.json"
                .to_owned(),
        ),
        (
            Error::EmptyTree("abc".to_owned()),
            "Trail data is damaged: Git tree abc is empty".to_owned(),
        ),
        (
            Error::TreeOrder("abc".to_owned()),
            "Trail data is damaged: the entries of Git tree abc are out of order".to_owned(),
        ),
        (
            Error::TreeMode {
                tree: "abc".to_owned(),
                entry: "x".to_owned(),
                mode: 0o100755,
            },
            "Trail data is damaged: entry `x` in Git tree abc has unexpected mode 100755"
                .to_owned(),
        ),
        (
            Error::WrongRecord(operation),
            format!("Trail data is damaged: change {operation} is stored in the wrong history"),
        ),
        (
            Error::MixedNode("abc".to_owned()),
            "Trail data is damaged: index node abc holds both history parts and index trees"
                .to_owned(),
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn each_error_with_a_cause_names_the_place_and_leaves_the_reason_to_the_cause() {
    let entity = EntityId::from(id('0'));
    let cases = [
        (
            Error::ConfigBytes {
                commit: "abc".to_owned(),
                source: trail_config::Error::Object,
            },
            "Trail data is damaged: config.json in commit abc isn't valid".to_owned(),
        ),
        (
            Error::Layout {
                tree: "abc".to_owned(),
                source: trail_layout::Error::EntityDirectory("x".to_owned()),
            },
            "Trail data is damaged: Git tree abc has an unexpected layout".to_owned(),
        ),
        (
            Error::ChunkName {
                tree: "abc".to_owned(),
                name: "x".to_owned(),
                source: "x".parse::<trail_prolly::ChunkName>().unwrap_err(),
            },
            "Trail data is damaged: `x` in Git tree abc isn't a valid history part name".to_owned(),
        ),
        (
            Error::InvalidLog {
                entity,
                tree: "abc".to_owned(),
                source: Box::new(Error::EmptyTree("def".to_owned())),
            },
            format!(
                "Trail data is damaged: the history of item {entity} in Git tree abc isn't valid"
            ),
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn each_error_about_a_write_says_what_cannot_be_written() {
    let entity = EntityId::from(id('0'));
    let cases = [
        (
            Error::EmptyTransaction,
            "A write needs at least one change".to_owned(),
        ),
        (
            Error::EmptyAppend,
            "An append needs at least one change".to_owned(),
        ),
        (
            Error::WrongType {
                expected: EntityType::Task,
                actual: EntityType::Project,
            },
            "A project change can't go on the task Git ref".to_owned(),
        ),
        (
            Error::WrongType {
                expected: EntityType::Task,
                actual: EntityType::Identity,
            },
            "An identity change can't go on the task Git ref".to_owned(),
        ),
        (
            Error::WrongType {
                expected: EntityType::Identity,
                actual: EntityType::Task,
            },
            "A task change can't go on the identity Git ref".to_owned(),
        ),
        (
            Error::MissingEntity(entity),
            format!("Item {entity} didn't exist when the write started"),
        ),
        (
            Error::EntityExists(entity),
            format!("Item {entity} already exists"),
        ),
        (
            Error::CreateOnExistingItem(entity),
            format!("A create change can't apply to existing item {entity}"),
        ),
        (
            Error::ChangeWithoutItem(OpKind::SetBody),
            "A set_body change has no item to apply to; the item's create change must come first".to_owned(),
        ),
        (
            Error::ChangeWithoutItem(OpKind::AddRelation),
            "An add_relation change has no item to apply to; the item's create change must come first".to_owned(),
        ),
        (
            Error::MergeAppend,
            "Can't add merge changes outside a merge".to_owned(),
        ),
        (
            Error::RefMoved {
                name: StoreRef::Config,
                expected: None,
                actual: None,
            },
            "Something else changed Git ref `refs/trail/config` while Trail was writing to it"
                .to_owned(),
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn a_backend_error_a_history_error_and_an_encode_error_show_their_own_messages() {
    let backend = Error::Backend("the disk is full".into());
    let history = Error::from(trail_prolly::Error::EmptyLog);
    let encode = Error::from(trail_op::Error::NotAnObject);

    assert_eq!(backend.to_string(), "the disk is full");
    assert_eq!(history.to_string(), "The history is empty");
    assert_eq!(encode.to_string(), "The change record isn't a JSON object");
}

#[test]
fn a_tree_entry_name_with_a_control_character_is_shown_escaped() {
    assert_eq!(
        Error::TreeMode {
            tree: "abc".to_owned(),
            entry: "a\nb".to_owned(),
            mode: 0o100755,
        }
        .to_string(),
        "Trail data is damaged: entry `a\\nb` in Git tree abc has unexpected mode 100755"
    );
    assert_eq!(
        Error::ChunkName {
            tree: "abc".to_owned(),
            name: "a\nb".to_owned(),
            source: "x".parse::<trail_prolly::ChunkName>().unwrap_err(),
        }
        .to_string(),
        "Trail data is damaged: `a\\nb` in Git tree abc isn't a valid history part name"
    );
}
