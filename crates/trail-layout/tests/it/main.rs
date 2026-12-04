use trail_layout::{RemoteName, StoreRef, entity_path, parse_entity_directory, type_directory};
use trail_op::EntityType;

#[test]
fn remote_names_accept_ascii_letters_digits_dots_dashes_and_underscores() {
    let name = "FoRk_2.post-build".parse::<RemoteName>().unwrap();
    assert_eq!(name.to_string(), "FoRk_2.post-build");
    for invalid in ["", "--upload-pack", "fork/team", "a b", "a\nb", "a:b", "é"] {
        assert!(invalid.parse::<RemoteName>().is_err(), "{invalid:?}");
    }
}

#[test]
fn a_remote_name_must_be_a_valid_tracking_ref_component() {
    for invalid in [".x", "..", "a..b", "x.lock"] {
        assert!(invalid.parse::<RemoteName>().is_err(), "{invalid:?}");
    }
}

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
fn unknown_type_directories_are_newer_but_malformed_and_misplaced_ones_are_corrupt() {
    use trail_layout::Error;

    assert!(type_directory(EntityType::Task, b"task").is_ok());
    assert_eq!(
        type_directory(EntityType::Task, b"future")
            .unwrap_err()
            .to_string(),
        "Trail data was written by a newer version of Trail"
    );
    assert!(matches!(
        type_directory(EntityType::Task, b"project"),
        Err(Error::WrongType(_))
    ));
    assert!(matches!(
        type_directory(EntityType::Task, b"not-a-type"),
        Err(Error::TypeDirectory(_))
    ));
    assert!(matches!(
        type_directory(EntityType::Task, &[0xff]),
        Err(Error::TypeDirectory(_))
    ));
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
    let id = "k3x9000000000000000000000000000000000000000000000000";
    assert_eq!(
        entity_path(EntityType::Task, id.parse().unwrap()),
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
        "Unexpected directory `not-a-type`"
    );
    assert_eq!(
        type_directory(EntityType::Task, b"project")
            .unwrap_err()
            .to_string(),
        "The `project` directory is on the wrong Git ref"
    );
    assert_eq!(
        parse_entity_directory([b"3", b"k"], id)
            .unwrap_err()
            .to_string(),
        format!(
            "`{}` isn't an item directory, or it's in the wrong place",
            String::from_utf8_lossy(id)
        )
    );
}

#[test]
fn a_directory_name_with_a_control_character_is_shown_escaped() {
    assert_eq!(
        trail_layout::Error::TypeDirectory("a\nb".to_owned()).to_string(),
        "Unexpected directory `a\\nb`"
    );
    assert_eq!(
        trail_layout::Error::EntityDirectory("a\nb".to_owned()).to_string(),
        "`a\\nb` isn't an item directory, or it's in the wrong place"
    );
}
