use std::fs;

use trail_render_record::{Error, RecordFile};

use crate::record;

fn file(dir: &tempfile::TempDir) -> RecordFile {
    RecordFile::for_working_tree(dir.path(), std::path::Path::new("/work/tree"))
}

#[test]
fn the_record_of_a_working_tree_is_in_the_render_directory_under_a_hash_of_its_path() {
    let dir = tempfile::tempdir().unwrap();

    let path = file(&dir).path().to_owned();
    let other = RecordFile::for_working_tree(dir.path(), std::path::Path::new("/work/other"));

    assert_eq!(path.parent().unwrap(), dir.path().join("trail/render"));
    let name = path.file_name().unwrap().to_str().unwrap();
    assert_eq!(name.len(), 16);
    assert!(
        name.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    assert_ne!(path, other.path());
}

#[test]
fn a_missing_record_loads_as_nothing_rendered() {
    let dir = tempfile::tempdir().unwrap();

    assert_eq!(file(&dir).load().unwrap(), None);
}

#[test]
fn a_saved_record_loads_again() {
    let dir = tempfile::tempdir().unwrap();
    let file = file(&dir);

    file.save(&record()).unwrap();

    assert_eq!(file.load().unwrap(), Some(record()));
}

#[test]
fn a_damaged_record_is_an_error_that_names_the_file_and_the_repair() {
    let dir = tempfile::tempdir().unwrap();
    let file = file(&dir);
    file.save(&record()).unwrap();
    fs::write(file.path(), b"garbage").unwrap();

    let error = file.load().unwrap_err();

    assert!(matches!(error, Error::Record { ref path, .. } if path == file.path()));
    assert_eq!(
        error.to_string(),
        format!(
            "Trail cannot use the task file record {}. Save any edits that you made to the task files. Then delete the record file, and Trail writes the task files again.",
            file.path().display()
        )
    );
}

#[test]
fn an_unreadable_record_file_and_a_failed_save_name_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = file(&dir);
    fs::create_dir_all(file.path()).unwrap();

    let error = file.load().unwrap_err();

    assert_eq!(
        error.to_string(),
        format!("Trail cannot access this file: {}", file.path().display())
    );
    let error = file.save(&record()).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!("Trail cannot write this file: {}", file.path().display())
    );
}

#[test]
fn a_record_from_a_newer_trail_says_to_update_trail_and_not_to_delete_the_record() {
    let dir = tempfile::tempdir().unwrap();
    let file = file(&dir);
    file.save(&record()).unwrap();
    let bytes = fs::read(file.path()).unwrap();
    let header = b"trail-render-record 1\n".len();
    fs::write(
        file.path(),
        [b"trail-render-record 2\n".as_slice(), &bytes[header..]].concat(),
    )
    .unwrap();

    let error = file.load().unwrap_err();

    assert!(matches!(error, Error::NewerRecord { version: 2, .. }));
    assert_eq!(
        error.to_string(),
        format!(
            "A newer version of Trail wrote the task file record {} (record format 2). Update Trail.",
            file.path().display()
        )
    );
}
