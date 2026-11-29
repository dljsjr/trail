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
            Error::MissingConfig(StoreRef::Config),
            "The Git ref refs/trail/config does not exist, so Trail is not set up in this repository. Run `trail init` to set it up.",
        ),
        (
            Error::AlreadyInitialized(StoreRef::Config),
            "Trail is already set up here: the Git ref refs/trail/config exists.",
        ),
        (
            Error::TrackedStore("refs/trail-remotes/origin/config".to_owned()),
            "The Git ref refs/trail-remotes/origin/config exists.",
        ),
        (
            Error::OrphanedRefs("refs/trail/tasks".to_owned()),
            "Some Trail data exists without shared settings. These Git refs exist: refs/trail/tasks",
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
            "Trail data is damaged: the commit abc of the shared settings has a parent. It must have none.".to_owned(),
        ),
        (
            Error::ConfigTree {
                commit: "abc".to_owned(),
            },
            "Trail data is damaged: the commit abc of the shared settings must hold only the file config.json.".to_owned(),
        ),
        (
            Error::EmptyTree("abc".to_owned()),
            "Trail data is damaged: the Git tree abc is empty.".to_owned(),
        ),
        (
            Error::TreeOrder("abc".to_owned()),
            "Trail data is damaged: the entries of the Git tree abc are not in order.".to_owned(),
        ),
        (
            Error::TreeMode {
                tree: "abc".to_owned(),
                entry: "x".to_owned(),
                mode: 0o100755,
            },
            "Trail data is damaged: the entry \"x\" in the Git tree abc has the unexpected mode 100755.".to_owned(),
        ),
        (
            Error::WrongRecord(operation),
            format!(
                "Trail data is damaged: the change {operation} belongs to another item, or to another kind of item, than its history."
            ),
        ),
        (
            Error::MixedNode("abc".to_owned()),
            "Trail data is damaged: the node abc of a history index holds both history parts and index trees.".to_owned(),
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
            "Trail data is damaged: the shared settings in the commit abc are not valid.".to_owned(),
        ),
        (
            Error::Layout {
                tree: "abc".to_owned(),
                source: trail_layout::Error::EntityDirectory("x".to_owned()),
            },
            "Trail data is damaged: the layout of the Git tree abc is not valid.".to_owned(),
        ),
        (
            Error::ChunkName {
                tree: "abc".to_owned(),
                name: "x".to_owned(),
                source: "x".parse::<trail_prolly::ChunkName>().unwrap_err(),
            },
            "Trail data is damaged: the name \"x\" in the Git tree abc is not a valid history part name.".to_owned(),
        ),
        (
            Error::InvalidLog {
                entity,
                tree: "abc".to_owned(),
                source: Box::new(Error::EmptyTree("def".to_owned())),
            },
            format!("The history of the item {entity} in the Git tree abc is not valid."),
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
            "A write needs at least one change.".to_owned(),
        ),
        (
            Error::EmptyAppend,
            "An append needs at least one change.".to_owned(),
        ),
        (
            Error::WrongType {
                expected: EntityType::Task,
                actual: EntityType::Project,
            },
            "A change of type project cannot go on the Git ref for task items.".to_owned(),
        ),
        (
            Error::MissingEntity(entity),
            format!("The item {entity} did not exist when the write started."),
        ),
        (
            Error::EntityExists(entity),
            format!("The item {entity} already exists."),
        ),
        (
            Error::CreateOnExistingItem(entity),
            format!("A change that creates an item cannot apply to the existing item {entity}."),
        ),
        (
            Error::ChangeWithoutItem(OpKind::SetBody),
            "The change set_body needs an item to apply to, but it has none. A change that creates an item must come first.".to_owned(),
        ),
        (
            Error::MergeAppend,
            "Trail cannot add merge changes outside a merge.".to_owned(),
        ),
        (
            Error::RefMoved {
                name: StoreRef::Config,
                expected: None,
                actual: None,
            },
            "The Git ref refs/trail/config changed while Trail was writing. Run your command again."
                .to_owned(),
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn a_backend_error_and_a_history_error_show_their_own_messages() {
    let backend = Error::Backend("the disk is full".into());
    let history = Error::from(trail_prolly::Error::EmptyLog);

    assert_eq!(backend.to_string(), "the disk is full");
    assert_eq!(history.to_string(), "The history is empty.");
}

#[test]
fn an_encode_error_says_that_the_new_change_was_not_written() {
    let error = Error::from(trail_op::Error::NotAnObject);

    assert_eq!(error.to_string(), "Trail cannot write the new change.");
}
