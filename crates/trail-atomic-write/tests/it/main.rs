use std::fs;

use trail_atomic_write::write;

#[test]
fn a_new_file_gets_the_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file");

    write(&path, b"one").unwrap();

    assert_eq!(fs::read(&path).unwrap(), b"one");
}

#[test]
fn an_existing_file_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file");
    fs::write(&path, b"a much longer old content").unwrap();

    write(&path, b"new").unwrap();

    assert_eq!(fs::read(&path).unwrap(), b"new");
}

#[test]
fn a_missing_directory_is_created() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a/b/file");

    write(&path, b"x").unwrap();

    assert_eq!(fs::read(&path).unwrap(), b"x");
}

#[test]
fn no_other_file_stays_in_the_directory() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file");
    write(&path, b"one").unwrap();
    write(&path, b"two").unwrap();

    let names: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();

    assert_eq!(names, ["file"]);
}

#[test]
fn a_failed_write_names_the_path_and_leaves_no_temporary_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("target");
    fs::create_dir(&path).unwrap();

    let error = write(&path, b"x").unwrap_err();

    assert_eq!(
        error.to_string(),
        format!("Trail cannot write this file: {}", path.display())
    );
    let names: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["target"]);
}
