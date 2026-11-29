use trail_layout::{StoreRef, entity_path, parse_entity_directory, type_directory};
use trail_op::EntityType;

#[test]
fn the_four_store_refs_have_fixed_names() {
    assert_eq!(StoreRef::Config.as_str(), "refs/trail/config");
    for (ty, name) in [
        (EntityType::Task, "refs/trail/tasks"),
        (EntityType::Project, "refs/trail/projects"),
        (EntityType::Identity, "refs/trail/identities"),
    ] {
        assert_eq!(StoreRef::Entity(ty).as_str(), name);
    }
}

#[test]
fn a_well_formed_unknown_type_is_allowed_but_a_misplaced_known_type_is_not() {
    assert_eq!(
        type_directory(EntityType::Task, b"future")
            .unwrap()
            .as_str(),
        "future"
    );
    assert!(type_directory(EntityType::Task, b"project").is_err());
    assert!(type_directory(EntityType::Task, b"not-a-type").is_err());
    assert!(type_directory(EntityType::Task, &[0xff]).is_err());
}

#[test]
fn refuses_an_id_in_the_wrong_shard() {
    let id = b"k3x9000000000000000000000000000000000000000000000000";
    assert!(parse_entity_directory([b"k", b"3"], id).is_ok());
    assert!(parse_entity_directory([b"3", b"k"], id).is_err());
    for invalid in [&id[..51], id.to_ascii_uppercase().as_slice(), &[0xff]] {
        assert!(parse_entity_directory([b"k", b"3"], invalid).is_err());
    }
}

#[test]
fn the_first_two_id_symbols_name_its_shards() {
    let ty = "task".parse().unwrap();
    let id = "k3x9000000000000000000000000000000000000000000000000";
    assert_eq!(
        entity_path(&ty, id.parse().unwrap()),
        ["task", "k", "3", id]
    );
}

#[test]
fn each_error_names_the_directory_that_is_wrong() {
    let id = b"k3x9000000000000000000000000000000000000000000000000";

    assert_eq!(
        type_directory(EntityType::Task, b"not-a-type")
            .unwrap_err()
            .to_string(),
        "The directory name \"not-a-type\" is not valid for a type of item."
    );
    assert_eq!(
        type_directory(EntityType::Task, b"project")
            .unwrap_err()
            .to_string(),
        "The project directory is in the wrong place. It belongs on another Git ref."
    );
    assert_eq!(
        parse_entity_directory([b"3", b"k"], id)
            .unwrap_err()
            .to_string(),
        format!(
            "The directory \"{}\" is not a valid item directory, or it is in the wrong place.",
            String::from_utf8_lossy(id)
        )
    );
}
